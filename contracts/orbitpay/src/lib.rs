#![no_std]
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, token, Address, BytesN, Env,
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum OrbitPayError {
    NotFound = 1,
    NotOpen = 2,
    DeadlineNotPassed = 3,
    DeadlinePassed = 4,
    InvalidAmount = 5,
    InsufficientBalance = 6,
    InsufficientAllowance = 7,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Open,
    Settled,
    Refunded,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Intent {
    pub buyer: Address,
    pub provider: Address,
    pub token: Address,
    pub amount: i128,
    pub job_hash: BytesN<32>,
    pub deadline_ledger: u32,
    pub status: Status,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    NextId,
    Intent(u64),
    Balance(Address, Address),          // (buyer, token)
    Allowance(Address, Address, Address), // (buyer, agent, token)
}

#[contract]
pub struct OrbitPay;

#[contractimpl]
impl OrbitPay {
    /// Deposit tokens into OrbitPay. Buyer must authorize.
    pub fn deposit(env: Env, buyer: Address, token: Address, amount: i128) -> Result<(), OrbitPayError> {
        buyer.require_auth();
        require_positive(amount)?;
        let client = token::Client::new(&env, &token);
        client.transfer(&buyer, &env.current_contract_address(), &amount);
        let bal = get_balance_internal(&env, &buyer, &token);
        set_balance(&env, &buyer, &token, bal + amount);
        env.events().publish(("orbitpay", "deposit"), (buyer, token, amount));
        Ok(())
    }

    /// Withdraw idle (unlocked) tokens.
    pub fn withdraw(env: Env, buyer: Address, token: Address, amount: i128) -> Result<(), OrbitPayError> {
        buyer.require_auth();
        require_positive(amount)?;
        let bal = get_balance_internal(&env, &buyer, &token);
        if bal < amount {
            return Err(OrbitPayError::InsufficientBalance);
        }
        set_balance(&env, &buyer, &token, bal - amount);
        let client = token::Client::new(&env, &token);
        client.transfer(&env.current_contract_address(), &buyer, &amount);
        env.events().publish(("orbitpay", "withdraw"), (buyer, token, amount));
        Ok(())
    }

    /// Set an agent spending cap for a specific buyer+token. Buyer must authorize.
    /// This is the delegated budget-cap edge: agents can pay up to `cap` without per-intent buyer auth.
    pub fn set_allowance(
        env: Env,
        buyer: Address,
        agent: Address,
        token: Address,
        cap: i128,
    ) -> Result<(), OrbitPayError> {
        buyer.require_auth();
        if cap < 0 {
            return Err(OrbitPayError::InvalidAmount);
        }
        env.storage()
            .persistent()
            .set(&DataKey::Allowance(buyer.clone(), agent.clone(), token.clone()), &cap);
        env.events().publish(("orbitpay", "allowance"), (buyer, agent, token, cap));
        Ok(())
    }

    /// Buyer creates a payment intent directly from their deposited balance.
    /// `job_hash` binds payment to a specific request/deliverable (e.g. SHA-256 of request payload).
    pub fn create_intent(
        env: Env,
        buyer: Address,
        provider: Address,
        token: Address,
        amount: i128,
        job_hash: BytesN<32>,
        deadline_ledger: u32,
    ) -> Result<u64, OrbitPayError> {
        buyer.require_auth();
        create_intent_internal(&env, buyer, provider, token, amount, job_hash, deadline_ledger)
    }

    /// Agent creates a payment intent on behalf of buyer, consuming delegated allowance.
    /// Agent must authorize; buyer's pre-deposited balance and allowance cap are enforced.
    pub fn create_intent_as_agent(
        env: Env,
        agent: Address,
        buyer: Address,
        provider: Address,
        token: Address,
        amount: i128,
        job_hash: BytesN<32>,
        deadline_ledger: u32,
    ) -> Result<u64, OrbitPayError> {
        agent.require_auth();
        require_positive(amount)?;
        let allowance = get_allowance_internal(&env, &buyer, &agent, &token);
        if allowance < amount {
            return Err(OrbitPayError::InsufficientAllowance);
        }
        env.storage().persistent().set(
            &DataKey::Allowance(buyer.clone(), agent.clone(), token.clone()),
            &(allowance - amount),
        );
        let id = create_intent_internal(&env, buyer.clone(), provider, token.clone(), amount, job_hash, deadline_ledger)?;
        env.events().publish(("orbitpay", "agent_spend"), (id, agent, buyer, token, amount));
        Ok(id)
    }

    /// Provider settles an open intent and receives locked funds.
    pub fn settle(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        ensure_open(&intent)?;
        if env.ledger().sequence() > intent.deadline_ledger {
            return Err(OrbitPayError::DeadlinePassed);
        }
        intent.provider.require_auth();

        intent.status = Status::Settled;
        env.storage().persistent().set(&DataKey::Intent(id), &intent);
        let client = token::Client::new(&env, &intent.token);
        client.transfer(&env.current_contract_address(), &intent.provider, &intent.amount);
        env.events().publish(("orbitpay", "settled"), (id, intent.provider.clone(), intent.amount));
        Ok(())
    }

    /// Buyer refunds an open intent after deadline back to their OrbitPay balance.
    pub fn refund(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        ensure_open(&intent)?;
        if env.ledger().sequence() <= intent.deadline_ledger {
            return Err(OrbitPayError::DeadlineNotPassed);
        }
        intent.buyer.require_auth();

        intent.status = Status::Refunded;
        env.storage().persistent().set(&DataKey::Intent(id), &intent);
        let bal = get_balance_internal(&env, &intent.buyer, &intent.token);
        set_balance(&env, &intent.buyer, &intent.token, bal + intent.amount);
        env.events().publish(("orbitpay", "refunded"), (id, intent.buyer.clone(), intent.amount));
        Ok(())
    }

    pub fn get_intent(env: Env, id: u64) -> Result<Intent, OrbitPayError> {
        load_intent(&env, id)
    }

    pub fn get_balance(env: Env, buyer: Address, token: Address) -> i128 {
        get_balance_internal(&env, &buyer, &token)
    }

    pub fn get_allowance(env: Env, buyer: Address, agent: Address, token: Address) -> i128 {
        get_allowance_internal(&env, &buyer, &agent, &token)
    }
}

fn create_intent_internal(
    env: &Env,
    buyer: Address,
    provider: Address,
    token: Address,
    amount: i128,
    job_hash: BytesN<32>,
    deadline_ledger: u32,
) -> Result<u64, OrbitPayError> {
    require_positive(amount)?;
    if deadline_ledger <= env.ledger().sequence() {
        return Err(OrbitPayError::DeadlinePassed);
    }
    let bal = get_balance_internal(env, &buyer, &token);
    if bal < amount {
        return Err(OrbitPayError::InsufficientBalance);
    }
    set_balance(env, &buyer, &token, bal - amount);

    let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(0);
    env.storage().instance().set(&DataKey::NextId, &(id + 1));

    let intent = Intent {
        buyer: buyer.clone(),
        provider,
        token: token.clone(),
        amount,
        job_hash,
        deadline_ledger,
        status: Status::Open,
    };
    env.storage().persistent().set(&DataKey::Intent(id), &intent);
    env.events().publish(("orbitpay", "created"), (id, buyer, token, amount));
    Ok(id)
}

fn load_intent(env: &Env, id: u64) -> Result<Intent, OrbitPayError> {
    env.storage()
        .persistent()
        .get(&DataKey::Intent(id))
        .ok_or(OrbitPayError::NotFound)
}

fn ensure_open(intent: &Intent) -> Result<(), OrbitPayError> {
    if intent.status != Status::Open {
        return Err(OrbitPayError::NotOpen);
    }
    Ok(())
}

fn require_positive(amount: i128) -> Result<(), OrbitPayError> {
    if amount <= 0 {
        return Err(OrbitPayError::InvalidAmount);
    }
    Ok(())
}

fn get_balance_internal(env: &Env, buyer: &Address, token: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Balance(buyer.clone(), token.clone()))
        .unwrap_or(0)
}

fn set_balance(env: &Env, buyer: &Address, token: &Address, amount: i128) {
    env.storage()
        .persistent()
        .set(&DataKey::Balance(buyer.clone(), token.clone()), &amount);
}

fn get_allowance_internal(env: &Env, buyer: &Address, agent: &Address, token: &Address) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Allowance(buyer.clone(), agent.clone(), token.clone()))
        .unwrap_or(0)
}

mod test;
