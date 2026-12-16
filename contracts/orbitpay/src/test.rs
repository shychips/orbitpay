#![cfg(test)]

extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token, Address, BytesN, Env,
};

fn setup_token<'a>(env: &Env, admin: &Address) -> (token::Client<'a>, token::StellarAssetClient<'a>) {
    let contract = env.register_stellar_asset_contract_v2(admin.clone());
    (
        token::Client::new(env, &contract.address()),
        token::StellarAssetClient::new(env, &contract.address()),
    )
}
fn job_hash(env: &Env) -> BytesN<32> { BytesN::from_array(env, &[7u8; 32]) }
fn deliverable_hash(env: &Env) -> BytesN<32> { BytesN::from_array(env, &[9u8; 32]) }

#[test]
fn create_deliver_release_happy_path() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let provider = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);

    client.deposit(&buyer, &token.address, &1_000);
    let id = client.create_intent(&buyer, &provider, &token.address, &500, &job_hash(&env), &200, &None);
    client.submit_delivery(&id, &deliverable_hash(&env), &50);
    client.release(&id);
    assert_eq!(token.balance(&provider), 500);
    let rep = client.get_reputation(&provider, &token.address);
    assert_eq!(rep.settled_count, 1);
    assert_eq!(rep.total_volume, 500);
}

#[test]
fn agent_policy_spend_and_caps() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let agent = Address::generate(&env);
    let provider = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);

    client.deposit(&buyer, &token.address, &1_000);
    client.set_policy(&buyer, &agent, &token.address, &300, &200, &0, &None);

    let id = client.create_intent_as_agent(&agent, &buyer, &provider, &token.address, &200, &job_hash(&env), &200, &None);
    let policy = client.get_policy(&buyer, &agent, &token.address);
    assert_eq!(policy.cap_remaining, 100);

    // exceeds remaining cap
    let res = client.try_create_intent_as_agent(&agent, &buyer, &provider, &token.address, &200, &job_hash(&env), &200, &None);
    assert_eq!(res, Err(Ok(OrbitPayError::InsufficientAllowance)));
    // exceeds max_per_intent (set new policy)
    client.set_policy(&buyer, &agent, &token.address, &500, &50, &0, &None);
    let res2 = client.try_create_intent_as_agent(&agent, &buyer, &provider, &token.address, &100, &job_hash(&env), &200, &None);
    assert_eq!(res2, Err(Ok(OrbitPayError::AmountExceedsPolicy)));

    client.submit_delivery(&id, &deliverable_hash(&env), &10);
    client.release(&id);
    assert_eq!(token.balance(&provider), 200);
}

#[test]
fn policy_expiry_and_provider_allowlist() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let agent = Address::generate(&env);
    let provider = Address::generate(&env);
    let other = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);
    client.deposit(&buyer, &token.address, &1_000);

    // provider allowlist
    client.set_policy(&buyer, &agent, &token.address, &500, &500, &0, &Some(provider.clone()));
    let res = client.try_create_intent_as_agent(&agent, &buyer, &other, &token.address, &100, &job_hash(&env), &200, &None);
    assert_eq!(res, Err(Ok(OrbitPayError::ProviderNotAllowed)));

    // expiry
    client.set_policy(&buyer, &agent, &token.address, &500, &500, &150, &None);
    env.ledger().with_mut(|l| l.sequence_number = 151);
    let res2 = client.try_create_intent_as_agent(&agent, &buyer, &provider, &token.address, &100, &job_hash(&env), &200, &None);
    assert_eq!(res2, Err(Ok(OrbitPayError::PolicyExpired)));
}

#[test]
fn claim_after_review_window_updates_reputation() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let provider = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);
    client.deposit(&buyer, &token.address, &500);
    let id = client.create_intent(&buyer, &provider, &token.address, &500, &job_hash(&env), &200, &None);
    client.submit_delivery(&id, &deliverable_hash(&env), &20);
    let early = client.try_claim(&id);
    assert_eq!(early, Err(Ok(OrbitPayError::ReviewNotPassed)));
    env.ledger().with_mut(|l| l.sequence_number = 121);
    client.claim(&id);
    let rep = client.get_reputation(&provider, &token.address);
    assert_eq!(rep.settled_count, 1);
    assert_eq!(rep.claimed_count, 1);
    assert_eq!(rep.total_volume, 500);
}

#[test]
fn refund_after_deadline_updates_reputation() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let provider = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);
    client.deposit(&buyer, &token.address, &400);
    let id = client.create_intent(&buyer, &provider, &token.address, &400, &job_hash(&env), &120, &None);
    env.ledger().with_mut(|l| l.sequence_number = 121);
    client.refund(&id);
    let rep = client.get_reputation(&provider, &token.address);
    assert_eq!(rep.refunded_count, 1);
    assert_eq!(client.get_intent(&id).status, Status::Refunded);
}

#[test]
fn arbiter_resolves_dispute() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let provider = Address::generate(&env);
    let arbiter = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);
    client.deposit(&buyer, &token.address, &500);

    // resolve to provider
    let id = client.create_intent(&buyer, &provider, &token.address, &200, &job_hash(&env), &200, &Some(arbiter.clone()));
    client.resolve(&id, &true);
    assert_eq!(token.balance(&provider), 200);
    assert_eq!(client.get_intent(&id).status, Status::Released);

    // resolve to buyer (refund path)
    let id2 = client.create_intent(&buyer, &provider, &token.address, &100, &job_hash(&env), &200, &Some(arbiter.clone()));
    client.resolve(&id2, &false);
    assert_eq!(client.get_balance(&buyer, &token.address), 300); // 500 deposited -200 -100 +100 refunded
    assert_eq!(client.get_intent(&id2).status, Status::Refunded);
}

#[test]
fn cannot_release_twice() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let provider = Address::generate(&env);
    let (token, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);
    client.deposit(&buyer, &token.address, &200);
    let id = client.create_intent(&buyer, &provider, &token.address, &200, &job_hash(&env), &200, &None);
    client.submit_delivery(&id, &deliverable_hash(&env), &10);
    client.release(&id);
    let res = client.try_release(&id);
    assert_eq!(res, Err(Ok(OrbitPayError::NotDelivered)));
}
