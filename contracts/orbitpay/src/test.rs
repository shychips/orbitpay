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

fn job_hash(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}

fn ctx() -> (Env, OrbitPayClient<'static>, token::Client<'static>, token::StellarAssetClient<'static>, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 100);
    let admin = Address::generate(&env);
    let buyer = Address::generate(&env);
    let provider = Address::generate(&env);
    let (token_client, token_admin) = setup_token(&env, &admin);
    token_admin.mint(&buyer, &1_000);
    let contract_id = env.register(OrbitPay, ());
    let client = OrbitPayClient::new(&env, &contract_id);
    // leak env via Box for 'static in helper return is awkward; instead build inline in tests
    // but we won't use this helper; keep tests explicit
    let _ = (client, token_client, token_admin, buyer, provider, admin);
    unreachable!()
}

#[test]
fn create_settle_happy_path() {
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
    let id = client.create_intent(&buyer, &provider, &token.address, &500, &job_hash(&env), &200);
    assert_eq!(id, 0);
    assert_eq!(token.balance(&buyer), 0);
    assert_eq!(token.balance(&contract_id), 1_000);
    assert_eq!(client.get_balance(&buyer, &token.address), 500);

    client.settle(&id);
    assert_eq!(token.balance(&provider), 500);
    assert_eq!(token.balance(&contract_id), 500);

    let intent = client.get_intent(&id);
    assert_eq!(intent.status, Status::Settled);
    assert_eq!(intent.amount, 500);
}

#[test]
fn agent_spend_with_allowance() {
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
    client.set_allowance(&buyer, &agent, &token.address, &300);

    let id = client.create_intent_as_agent(&agent, &buyer, &provider, &token.address, &200, &job_hash(&env), &200);
    assert_eq!(client.get_allowance(&buyer, &agent, &token.address), 100);
    assert_eq!(client.get_balance(&buyer, &token.address), 800);

    client.settle(&id);
    assert_eq!(token.balance(&provider), 200);
}

#[test]
fn agent_cannot_exceed_allowance() {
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
    client.set_allowance(&buyer, &agent, &token.address, &100);

    let res = client.try_create_intent_as_agent(&agent, &buyer, &provider, &token.address, &200, &job_hash(&env), &200);
    assert_eq!(res, Err(Ok(OrbitPayError::InsufficientAllowance)));
}

#[test]
fn refund_after_deadline() {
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
    let id = client.create_intent(&buyer, &provider, &token.address, &400, &job_hash(&env), &120);
    env.ledger().with_mut(|l| l.sequence_number = 121);
    client.refund(&id);

    assert_eq!(client.get_balance(&buyer, &token.address), 400);
    client.withdraw(&buyer, &token.address, &400);
    assert_eq!(token.balance(&buyer), 1_000);
    let intent = client.get_intent(&id);
    assert_eq!(intent.status, Status::Refunded);
}

#[test]
fn cannot_refund_before_deadline() {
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
    let id = client.create_intent(&buyer, &provider, &token.address, &400, &job_hash(&env), &120);
    let res = client.try_refund(&id);
    assert_eq!(res, Err(Ok(OrbitPayError::DeadlineNotPassed)));
}

#[test]
fn cannot_settle_twice() {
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
    let id = client.create_intent(&buyer, &provider, &token.address, &200, &job_hash(&env), &200);
    client.settle(&id);
    let res = client.try_settle(&id);
    assert_eq!(res, Err(Ok(OrbitPayError::NotOpen)));
}
