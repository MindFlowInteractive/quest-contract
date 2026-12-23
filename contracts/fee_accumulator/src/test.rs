#![cfg(test)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::Client as TokenClient,
    token::StellarAssetClient,
    Address, Env,
};

fn create_token_contract<'a>(env: &Env, admin: &Address) -> (Address, TokenClient<'a>) {
    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let address = sac.address();
    (address.clone(), TokenClient::new(env, &address))
}

fn setup_fee_accumulator(env: &Env) -> (FeeAccumulatorContractClient<'_>, Address, Address, TokenClient<'_>) {
    let admin = Address::generate(env);
    let game_contract = Address::generate(env);
    let token_admin = Address::generate(env);

    let (token_addr, token_client) = create_token_contract(env, &token_admin);

    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(env, &contract_id);

    client.initialize(&admin, &86400u64);
    client.add_authorized(&admin, &game_contract);

    (client, admin, game_contract, token_client)
}

#[test]
fn test_initialize() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let withdrawal_delay = 86400u64;

    client.initialize(&admin, &withdrawal_delay);

    let config = client.get_config();
    assert_eq!(config.admin, admin);
    assert_eq!(config.withdrawal_delay, withdrawal_delay);
}

#[test]
#[should_panic(expected = "Already initialized")]
fn test_double_initialize() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let withdrawal_delay = 86400u64;

    client.initialize(&admin, &withdrawal_delay);
    client.initialize(&admin, &withdrawal_delay);
}

#[test]
fn test_add_authorized() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let withdrawal_delay = 86400u64;

    client.initialize(&admin, &withdrawal_delay);
    client.add_authorized(&admin, &game_contract);

    assert!(client.is_authorized(&game_contract));
}

#[test]
#[should_panic(expected = "Admin only")]
fn test_unauthorized_add_authorized() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let unauthorized = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let withdrawal_delay = 86400u64;

    client.initialize(&admin, &withdrawal_delay);
    client.add_authorized(&unauthorized, &game_contract);
}

#[test]
fn test_remove_authorized() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let withdrawal_delay = 86400u64;

    client.initialize(&admin, &withdrawal_delay);
    client.add_authorized(&admin, &game_contract);
    assert!(client.is_authorized(&game_contract));

    client.remove_authorized(&admin, &game_contract);
    assert!(!client.is_authorized(&game_contract));
}

#[test]
#[should_panic(expected = "Unauthorized caller")]
fn test_unauthorized_deposit() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let unauthorized = Address::generate(&env);
    let token = Address::generate(&env);
    let withdrawal_delay = 86400u64;

    client.initialize(&admin, &withdrawal_delay);
    client.deposit_fee(&unauthorized, &token, &100);
}

#[test]
fn test_deposit_fee() {
    let env = Env::default();
    let (client, admin, game_contract, token_client) = setup_fee_accumulator(&env);
    let token_addr = token_client.address;

    // Mint tokens to game contract
    let token_admin = Address::generate(&env);
    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);

    client.deposit_fee(&game_contract, &token_addr, &100);

    let balance = client.get_fee_balance(&token_addr);
    assert_eq!(balance, 100);
}

#[test]
fn test_propose_withdrawal() {
    let env = Env::default();
    let (client, admin, game_contract, token_client) = setup_fee_accumulator(&env);
    let token_addr = token_client.address;
    let recipient = Address::generate(&env);

    // Mint and deposit
    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);
    client.deposit_fee(&game_contract, &token_addr, &100);

    let proposal_id = client.propose_withdrawal(&admin, &token_addr, &50, &recipient);
    assert_eq!(proposal_id, 1);

    let proposal = client.get_proposal(&proposal_id);
    assert_eq!(proposal.amount, 50);
    assert_eq!(proposal.recipient, recipient);
    assert!(!proposal.is_cancelled);
    assert!(!proposal.is_executed);
}

#[test]
#[should_panic(expected = "Insufficient balance")]
fn test_propose_withdrawal_insufficient_balance() {
    let env = Env::default();
    let (client, admin, _, token_client) = setup_fee_accumulator(&env);
    let token_addr = token_client.address;
    let recipient = Address::generate(&env);

    client.propose_withdrawal(&admin, &token_addr, &100, &recipient);
}

#[test]
fn test_cancel_withdrawal() {
    let env = Env::default();
    let (client, admin, game_contract, token_client) = setup_fee_accumulator(&env);
    let token_addr = token_client.address;
    let recipient = Address::generate(&env);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);
    client.deposit_fee(&game_contract, &token_addr, &100);

    let proposal_id = client.propose_withdrawal(&admin, &token_addr, &50, &recipient);
    client.cancel_withdrawal(&admin, &proposal_id);

    let proposal = client.get_proposal(&proposal_id);
    assert!(proposal.is_cancelled);
}

#[test]
#[should_panic(expected = "Delay period not elapsed")]
fn test_execute_withdrawal_before_delay() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let recipient = Address::generate(&env);

    let (token_addr, token_client) = create_token_contract(&env, &token_admin);

    client.initialize(&admin, &86400u64);
    client.add_authorized(&admin, &game_contract);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);
    client.deposit_fee(&game_contract, &token_addr, &100);

    let proposal_id = client.propose_withdrawal(&admin, &token_addr, &50, &recipient);
    client.execute_withdrawal(&admin, &proposal_id);
}

#[test]
fn test_execute_withdrawal_after_delay() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let recipient = Address::generate(&env);

    let (token_addr, token_client) = create_token_contract(&env, &token_admin);

    client.initialize(&admin, &100u64);
    client.add_authorized(&admin, &game_contract);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);
    client.deposit_fee(&game_contract, &token_addr, &100);

    let proposal_id = client.propose_withdrawal(&admin, &token_addr, &50, &recipient);

    env.ledger().set_timestamp(env.ledger().timestamp() + 101);

    client.execute_withdrawal(&admin, &proposal_id);

    let proposal = client.get_proposal(&proposal_id);
    assert!(proposal.is_executed);

    let balance = client.get_fee_balance(&token_addr);
    assert_eq!(balance, 50);
}

#[test]
#[should_panic(expected = "Insufficient balance at execution time")]
fn test_execute_withdrawal_balance_changed() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let recipient = Address::generate(&env);

    let (token_addr, token_client) = create_token_contract(&env, &token_admin);

    client.initialize(&admin, &100u64);
    client.add_authorized(&admin, &game_contract);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);
    client.deposit_fee(&game_contract, &token_addr, &100);

    let proposal_id = client.propose_withdrawal(&admin, &token_addr, &100, &recipient);

    env.ledger().set_timestamp(env.ledger().timestamp() + 101);

    // Execute another withdrawal first to reduce balance
    let recipient2 = Address::generate(&env);
    let proposal_id2 = client.propose_withdrawal(&admin, &token_addr, &50, &recipient2);
    client.execute_withdrawal(&admin, &proposal_id2);

    // Now try to execute the first proposal which should fail
    client.execute_withdrawal(&admin, &proposal_id);
}

#[test]
#[should_panic(expected = "Proposal is cancelled")]
fn test_execute_cancelled_proposal() {
    let env = Env::default();
    let contract_id = env.register_contract(None, FeeAccumulatorContract);
    let client = FeeAccumulatorContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let game_contract = Address::generate(&env);
    let token_admin = Address::generate(&env);
    let recipient = Address::generate(&env);

    let (token_addr, token_client) = create_token_contract(&env, &token_admin);

    client.initialize(&admin, &100u64);
    client.add_authorized(&admin, &game_contract);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&game_contract, &1000);
    client.deposit_fee(&game_contract, &token_addr, &100);

    let proposal_id = client.propose_withdrawal(&admin, &token_addr, &50, &recipient);
    client.cancel_withdrawal(&admin, &proposal_id);

    env.ledger().set_timestamp(env.ledger().timestamp() + 101);

    client.execute_withdrawal(&admin, &proposal_id);
}
