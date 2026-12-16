#![no_std]
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, token, Address, BytesN, Env,
};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum OrbitPayError {
    NotFound = 1,
    NotOpen = 2,
    NotDelivered = 3,
    DeadlineNotPassed = 4,
    DeadlinePassed = 5,
    InvalidAmount = 6,
    InsufficientBalance = 7,
    InsufficientAllowance = 8,
    ReviewNotPassed = 9,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Open,
    Delivered,
    Released,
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
    pub deliverable_hash: Option<BytesN<32>>,
    pub deadline_ledger: u32,
    pub review_deadline: u32,
    pub status: Status,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    NextId,
    Intent(u64),
    Balance(Address, Address),            // (buyer, token)
    Allowance(Address, Address, Address), // (buyer, agent, token)
}

#[contractevent(topics = ["orbitpay", "deposit"])]
pub struct DepositEvent {
    #[topic]
    pub buyer: Address,
    pub token: Address,
    pub amount: i128,
}

#[contractevent(topics = ["orbitpay", "withdraw"])]
pub struct WithdrawEvent {
    #[topic]
    pub buyer: Address,
    pub token: Address,
    pub amount: i128,
}

#[contractevent(topics = ["orbitpay", "allowance"])]
pub struct AllowanceEvent {
    #[topic]
    pub buyer: Address,
    #[topic]
    pub agent: Address,
    pub token: Address,
    pub cap: i128,
}

#[contractevent(topics = ["orbitpay", "created"])]
pub struct CreatedEvent {
    #[topic]
    pub id: u64,
    pub buyer: Address,
    pub token: Address,
    pub amount: i128,
}

#[contractevent(topics = ["orbitpay", "agent_spend"])]
pub struct AgentSpendEvent {
    #[topic]
    pub id: u64,
    #[topic]
    pub agent: Address,
    pub buyer: Address,
    pub token: Address,
    pub amount: i128,
}

#[contractevent(topics = ["orbitpay", "delivered"])]
pub struct DeliveredEvent {
    #[topic]
    pub id: u64,
    #[topic]
    pub provider: Address,
    pub deliverable_hash: BytesN<32>,
}

#[contractevent(topics = ["orbitpay", "released"])]
pub struct ReleasedEvent {
    #[topic]
    pub id: u64,
    pub buyer: Address,
    pub provider: Address,
}

#[contractevent(topics = ["orbitpay", "claimed"])]
pub struct ClaimedEvent {
    #[topic]
    pub id: u64,
    pub provider: Address,
    pub amount: i128,
}

#[contractevent(topics = ["orbitpay", "refunded"])]
pub struct RefundedEvent {
    #[topic]
    pub id: u64,
    pub buyer: Address,
    pub amount: i128,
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
        DepositEvent { buyer, token, amount }.publish(&env);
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
        WithdrawEvent { buyer, token, amount }.publish(&env);
        Ok(())
    }

    /// Set an agent spending cap for a specific buyer+token. Buyer must authorize.
    /// Delegated budget cap: agent can create intents up to `cap` without per-intent buyer auth.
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
        AllowanceEvent { buyer, agent, token, cap }.publish(&env);
        Ok(())
    }

    /// Buyer creates a job-bound payment intent from deposited balance.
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

    /// Agent creates a job-bound intent on behalf of buyer, consuming delegated allowance.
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
        AgentSpendEvent { id, agent, buyer, token, amount }.publish(&env);
        Ok(id)
    }

    /// Provider submits delivery proof for an open intent before deadline.
    /// Starts the review window; buyer may release, or provider may claim after window.
    pub fn submit_delivery(
        env: Env,
        id: u64,
        deliverable_hash: BytesN<32>,
        review_window_ledgers: u32,
    ) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Open {
            return Err(OrbitPayError::NotOpen);
        }
        if env.ledger().sequence() > intent.deadline_ledger {
            return Err(OrbitPayError::DeadlinePassed);
        }
        intent.provider.require_auth();

        intent.deliverable_hash = Some(deliverable_hash.clone());
        intent.review_deadline = env.ledger().sequence() + review_window_ledgers;
        intent.status = Status::Delivered;
        env.storage().persistent().set(&DataKey::Intent(id), &intent);
        DeliveredEvent { id, provider: intent.provider.clone(), deliverable_hash }.publish(&env);
        Ok(())
    }

    /// Buyer releases a delivered intent to the provider.
    pub fn release(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Delivered {
            return Err(OrbitPayError::NotDelivered);
        }
        intent.buyer.require_auth();
        pay_provider(&env, &mut intent, id)?;
        ReleasedEvent { id, buyer: intent.buyer.clone(), provider: intent.provider.clone() }.publish(&env);
        Ok(())
    }

    /// Provider claims a delivered intent after the review window (anti-ghosting).
    pub fn claim(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Delivered {
            return Err(OrbitPayError::NotDelivered);
        }
        if env.ledger().sequence() <= intent.review_deadline {
            return Err(OrbitPayError::ReviewNotPassed);
        }
        intent.provider.require_auth();
        pay_provider(&env, &mut intent, id)?;
        ClaimedEvent { id, provider: intent.provider.clone(), amount: intent.amount }.publish(&env);
        Ok(())
    }

    /// Buyer refunds an open intent after the delivery deadline (no delivery).
    pub fn refund(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Open {
            return Err(OrbitPayError::NotOpen);
        }
        if env.ledger().sequence() <= intent.deadline_ledger {
            return Err(OrbitPayError::DeadlineNotPassed);
        }
        intent.buyer.require_auth();

        intent.status = Status::Refunded;
        env.storage().persistent().set(&DataKey::Intent(id), &intent);
        let bal = get_balance_internal(&env, &intent.buyer, &intent.token);
        set_balance(&env, &intent.buyer, &intent.token, bal + intent.amount);
        RefundedEvent { id, buyer: intent.buyer.clone(), amount: intent.amount }.publish(&env);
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

fn pay_provider(env: &Env, intent: &mut Intent, id: u64) -> Result<(), OrbitPayError> {
    intent.status = Status::Released;
    env.storage().persistent().set(&DataKey::Intent(id), intent);
    let client = token::Client::new(env, &intent.token);
    client.transfer(&env.current_contract_address(), &intent.provider, &intent.amount);
    Ok(())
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
        deliverable_hash: None,
        deadline_ledger,
        review_deadline: 0,
        status: Status::Open,
    };
    env.storage().persistent().set(&DataKey::Intent(id), &intent);
    CreatedEvent { id, buyer, token, amount }.publish(env);
    Ok(id)
}

fn load_intent(env: &Env, id: u64) -> Result<Intent, OrbitPayError> {
    env.storage()
        .persistent()
        .get(&DataKey::Intent(id))
        .ok_or(OrbitPayError::NotFound)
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
