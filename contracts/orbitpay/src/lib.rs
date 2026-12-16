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
    PolicyExpired = 10,
    ProviderNotAllowed = 11,
    AmountExceedsPolicy = 12,
    NoArbiter = 13,
    AlreadyResolved = 14,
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
    pub arbiter: Option<Address>,
    pub status: Status,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentPolicy {
    pub cap_remaining: i128,
    pub max_per_intent: i128,
    pub expiry_ledger: u32,          // 0 = no expiry
    pub provider: Option<Address>,   // None = any provider
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct Reputation {
    pub settled_count: u32,
    pub claimed_count: u32,
    pub refunded_count: u32,
    pub total_volume: i128,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    NextId,
    Intent(u64),
    Balance(Address, Address),            // (buyer, token)
    Policy(Address, Address, Address),    // (buyer, agent, token)
    Reputation(Address, Address),         // (provider, token)
}

#[contractevent(topics = ["orbitpay", "deposit"])]
pub struct DepositEvent { #[topic] pub buyer: Address, pub token: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "withdraw"])]
pub struct WithdrawEvent { #[topic] pub buyer: Address, pub token: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "policy"])]
pub struct PolicyEvent { #[topic] pub buyer: Address, #[topic] pub agent: Address, pub token: Address, pub cap_remaining: i128, pub max_per_intent: i128, pub expiry_ledger: u32 }
#[contractevent(topics = ["orbitpay", "created"])]
pub struct CreatedEvent { #[topic] pub id: u64, pub buyer: Address, pub provider: Address, pub token: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "agent_spend"])]
pub struct AgentSpendEvent { #[topic] pub id: u64, #[topic] pub agent: Address, pub buyer: Address, pub token: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "delivered"])]
pub struct DeliveredEvent { #[topic] pub id: u64, #[topic] pub provider: Address, pub deliverable_hash: BytesN<32> }
#[contractevent(topics = ["orbitpay", "released"])]
pub struct ReleasedEvent { #[topic] pub id: u64, pub buyer: Address, pub provider: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "claimed"])]
pub struct ClaimedEvent { #[topic] pub id: u64, pub provider: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "refunded"])]
pub struct RefundedEvent { #[topic] pub id: u64, pub buyer: Address, pub amount: i128 }
#[contractevent(topics = ["orbitpay", "resolved"])]
pub struct ResolvedEvent { #[topic] pub id: u64, pub arbiter: Address, pub to_provider: bool, pub amount: i128 }

#[contract]
pub struct OrbitPay;

#[contractimpl]
impl OrbitPay {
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

    pub fn withdraw(env: Env, buyer: Address, token: Address, amount: i128) -> Result<(), OrbitPayError> {
        buyer.require_auth();
        require_positive(amount)?;
        let bal = get_balance_internal(&env, &buyer, &token);
        if bal < amount { return Err(OrbitPayError::InsufficientBalance); }
        set_balance(&env, &buyer, &token, bal - amount);
        let client = token::Client::new(&env, &token);
        client.transfer(&env.current_contract_address(), &buyer, &amount);
        WithdrawEvent { buyer, token, amount }.publish(&env);
        Ok(())
    }

    /// Set an agent spend policy (delegated budget cap). Buyer must authorize.
    /// Enforces max per intent, expiry, and optional provider allowlist on agent-created intents.
    pub fn set_policy(
        env: Env,
        buyer: Address,
        agent: Address,
        token: Address,
        cap_remaining: i128,
        max_per_intent: i128,
        expiry_ledger: u32,
        provider: Option<Address>,
    ) -> Result<(), OrbitPayError> {
        buyer.require_auth();
        if cap_remaining < 0 || max_per_intent < 0 { return Err(OrbitPayError::InvalidAmount); }
        let policy = AgentPolicy { cap_remaining, max_per_intent, expiry_ledger, provider };
        env.storage().persistent().set(&DataKey::Policy(buyer.clone(), agent.clone(), token.clone()), &policy);
        PolicyEvent { buyer, agent, token, cap_remaining, max_per_intent, expiry_ledger }.publish(&env);
        Ok(())
    }

    /// Buyer creates a job-bound payment intent from deposited balance.
    pub fn create_intent(
        env: Env,
        buyer: Address,
        provider: Address,
        token: Address,
        amount: i128,
        job_hash: BytesN<32>,
        deadline_ledger: u32,
        arbiter: Option<Address>,
    ) -> Result<u64, OrbitPayError> {
        buyer.require_auth();
        create_intent_internal(&env, buyer, provider, token, amount, job_hash, deadline_ledger, arbiter)
    }

    /// Agent creates a job-bound intent on behalf of buyer, enforcing on-chain policy.
    pub fn create_intent_as_agent(
        env: Env,
        agent: Address,
        buyer: Address,
        provider: Address,
        token: Address,
        amount: i128,
        job_hash: BytesN<32>,
        deadline_ledger: u32,
        arbiter: Option<Address>,
    ) -> Result<u64, OrbitPayError> {
        agent.require_auth();
        require_positive(amount)?;
        let mut policy: AgentPolicy = env.storage().persistent()
            .get(&DataKey::Policy(buyer.clone(), agent.clone(), token.clone()))
            .unwrap_or(AgentPolicy { cap_remaining: 0, max_per_intent: 0, expiry_ledger: 0, provider: None });
        if policy.expiry_ledger != 0 && env.ledger().sequence() > policy.expiry_ledger {
            return Err(OrbitPayError::PolicyExpired);
        }
        if policy.max_per_intent > 0 && amount > policy.max_per_intent {
            return Err(OrbitPayError::AmountExceedsPolicy);
        }
        if let Some(ref allowed) = policy.provider {
            if allowed != &provider { return Err(OrbitPayError::ProviderNotAllowed); }
        }
        if policy.cap_remaining < amount { return Err(OrbitPayError::InsufficientAllowance); }
        policy.cap_remaining -= amount;
        env.storage().persistent().set(&DataKey::Policy(buyer.clone(), agent.clone(), token.clone()), &policy);

        let id = create_intent_internal(&env, buyer.clone(), provider.clone(), token.clone(), amount, job_hash, deadline_ledger, arbiter)?;
        AgentSpendEvent { id, agent, buyer, token, amount }.publish(&env);
        Ok(id)
    }

    /// Provider submits delivery proof for an open intent before deadline.
    pub fn submit_delivery(env: Env, id: u64, deliverable_hash: BytesN<32>, review_window_ledgers: u32) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Open { return Err(OrbitPayError::NotOpen); }
        if env.ledger().sequence() > intent.deadline_ledger { return Err(OrbitPayError::DeadlinePassed); }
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
        if intent.status != Status::Delivered { return Err(OrbitPayError::NotDelivered); }
        intent.buyer.require_auth();
        pay_provider(&env, &mut intent, id, false)?;
        ReleasedEvent { id, buyer: intent.buyer.clone(), provider: intent.provider.clone(), amount: intent.amount }.publish(&env);
        Ok(())
    }

    /// Provider claims a delivered intent after the review window (anti-ghosting).
    pub fn claim(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Delivered { return Err(OrbitPayError::NotDelivered); }
        if env.ledger().sequence() <= intent.review_deadline { return Err(OrbitPayError::ReviewNotPassed); }
        intent.provider.require_auth();
        pay_provider(&env, &mut intent, id, true)?;
        ClaimedEvent { id, provider: intent.provider.clone(), amount: intent.amount }.publish(&env);
        Ok(())
    }

    /// Buyer refunds an open intent after the delivery deadline (no delivery).
    pub fn refund(env: Env, id: u64) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status != Status::Open { return Err(OrbitPayError::NotOpen); }
        if env.ledger().sequence() <= intent.deadline_ledger { return Err(OrbitPayError::DeadlineNotPassed); }
        intent.buyer.require_auth();
        do_refund(&env, &mut intent, id)?;
        RefundedEvent { id, buyer: intent.buyer.clone(), amount: intent.amount }.publish(&env);
        Ok(())
    }

    /// Arbiter resolves a disputed intent (Open or Delivered) to provider or buyer.
    pub fn resolve(env: Env, id: u64, to_provider: bool) -> Result<(), OrbitPayError> {
        let mut intent = load_intent(&env, id)?;
        if intent.status == Status::Released || intent.status == Status::Refunded {
            return Err(OrbitPayError::AlreadyResolved);
        }
        let arbiter = intent.arbiter.clone().ok_or(OrbitPayError::NoArbiter)?;
        arbiter.require_auth();
        if to_provider {
            pay_provider(&env, &mut intent, id, false)?;
        } else {
            do_refund(&env, &mut intent, id)?;
        }
        ResolvedEvent { id, arbiter, to_provider, amount: intent.amount }.publish(&env);
        Ok(())
    }

    pub fn get_intent(env: Env, id: u64) -> Result<Intent, OrbitPayError> { load_intent(&env, id) }
    pub fn get_balance(env: Env, buyer: Address, token: Address) -> i128 { get_balance_internal(&env, &buyer, &token) }
    pub fn get_policy(env: Env, buyer: Address, agent: Address, token: Address) -> AgentPolicy {
        env.storage().persistent().get(&DataKey::Policy(buyer, agent, token))
            .unwrap_or(AgentPolicy { cap_remaining: 0, max_per_intent: 0, expiry_ledger: 0, provider: None })
    }
    pub fn get_reputation(env: Env, provider: Address, token: Address) -> Reputation {
        env.storage().persistent().get(&DataKey::Reputation(provider, token)).unwrap_or_default()
    }
}

fn pay_provider(env: &Env, intent: &mut Intent, id: u64, claimed: bool) -> Result<(), OrbitPayError> {
    intent.status = Status::Released;
    env.storage().persistent().set(&DataKey::Intent(id), intent);
    let client = token::Client::new(env, &intent.token);
    client.transfer(&env.current_contract_address(), &intent.provider, &intent.amount);
    let mut rep = get_rep_internal(env, &intent.provider, &intent.token);
    rep.settled_count += 1;
    if claimed { rep.claimed_count += 1; }
    rep.total_volume += intent.amount;
    set_rep(env, &intent.provider, &intent.token, &rep);
    Ok(())
}

fn do_refund(env: &Env, intent: &mut Intent, id: u64) -> Result<(), OrbitPayError> {
    intent.status = Status::Refunded;
    env.storage().persistent().set(&DataKey::Intent(id), intent);
    let bal = get_balance_internal(env, &intent.buyer, &intent.token);
    set_balance(env, &intent.buyer, &intent.token, bal + intent.amount);
    let mut rep = get_rep_internal(env, &intent.provider, &intent.token);
    rep.refunded_count += 1;
    set_rep(env, &intent.provider, &intent.token, &rep);
    Ok(())
}

fn create_intent_internal(
    env: &Env, buyer: Address, provider: Address, token: Address, amount: i128,
    job_hash: BytesN<32>, deadline_ledger: u32, arbiter: Option<Address>,
) -> Result<u64, OrbitPayError> {
    require_positive(amount)?;
    if deadline_ledger <= env.ledger().sequence() { return Err(OrbitPayError::DeadlinePassed); }
    let bal = get_balance_internal(env, &buyer, &token);
    if bal < amount { return Err(OrbitPayError::InsufficientBalance); }
    set_balance(env, &buyer, &token, bal - amount);

    let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(0);
    env.storage().instance().set(&DataKey::NextId, &(id + 1));

    let intent = Intent {
        buyer: buyer.clone(), provider: provider.clone(), token: token.clone(), amount, job_hash,
        deliverable_hash: None, deadline_ledger, review_deadline: 0, arbiter, status: Status::Open,
    };
    env.storage().persistent().set(&DataKey::Intent(id), &intent);
    CreatedEvent { id, buyer, provider, token, amount }.publish(env);
    Ok(id)
}

fn load_intent(env: &Env, id: u64) -> Result<Intent, OrbitPayError> {
    env.storage().persistent().get(&DataKey::Intent(id)).ok_or(OrbitPayError::NotFound)
}
fn require_positive(amount: i128) -> Result<(), OrbitPayError> {
    if amount <= 0 { return Err(OrbitPayError::InvalidAmount); } Ok(())
}
fn get_balance_internal(env: &Env, buyer: &Address, token: &Address) -> i128 {
    env.storage().persistent().get(&DataKey::Balance(buyer.clone(), token.clone())).unwrap_or(0)
}
fn set_balance(env: &Env, buyer: &Address, token: &Address, amount: i128) {
    env.storage().persistent().set(&DataKey::Balance(buyer.clone(), token.clone()), &amount);
}
fn get_rep_internal(env: &Env, provider: &Address, token: &Address) -> Reputation {
    env.storage().persistent().get(&DataKey::Reputation(provider.clone(), token.clone())).unwrap_or_default()
}
fn set_rep(env: &Env, provider: &Address, token: &Address, rep: &Reputation) {
    env.storage().persistent().set(&DataKey::Reputation(provider.clone(), token.clone()), rep);
}

mod test;
