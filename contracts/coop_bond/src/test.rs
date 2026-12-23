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

fn setup_coop_bond(env: &Env) -> (CoopBondContractClient<'_>, Address, Address, TokenClient<'_>) {
    let admin = Address::generate(env);
    let reward_pool = Address::generate(env);
    let token_admin = Address::generate(env);

    let (token_addr, token_client) = create_token_contract(env, &token_admin);

    let contract_id = env.register_contract(None, CoopBondContract);
    let client = CoopBondContractClient::new(env, &contract_id);

    client.initialize(&admin, &reward_pool);

    (client, admin, reward_pool, token_client)
}

#[test]
fn test_initialize() {
    let env = Env::default();
    let contract_id = env.register_contract(None, CoopBondContract);
    let client = CoopBondContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let reward_pool = Address::generate(&env);

    client.initialize(&admin, &reward_pool);

    let config = client.get_config();
    assert_eq!(config.admin, admin);
    assert_eq!(config.reward_pool, reward_pool);
}

#[test]
#[should_panic(expected = "Already initialized")]
fn test_double_initialize() {
    let env = Env::default();
    let contract_id = env.register_contract(None, CoopBondContract);
    let client = CoopBondContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let reward_pool = Address::generate(&env);

    client.initialize(&admin, &reward_pool);
    client.initialize(&admin, &reward_pool);
}

#[test]
fn test_create_team() {
    let env = Env::default();
    let (client, _, _, _) = setup_coop_bond(&env);

    let creator = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    assert_eq!(team_id, 1);

    let team = client.get_team(&team_id);
    assert_eq!(team.id, team_id);
    assert_eq!(team.name, name);
    assert_eq!(team.members.len(), 1);
}

#[test]
fn test_join_team() {
    let env = Env::default();
    let (client, _, _, _) = setup_coop_bond(&env);

    let creator = Address::generate(&env);
    let member = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    client.join_team(&team_id, &member);

    let team = client.get_team(&team_id);
    assert_eq!(team.members.len(), 2);
}

#[test]
#[should_panic(expected = "Already a member")]
fn test_join_team_already_member() {
    let env = Env::default();
    let (client, _, _, _) = setup_coop_bond(&env);

    let creator = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    client.join_team(&team_id, &creator);
}

#[test]
fn test_create_bond() {
    let env = Env::default();
    let (client, _, _, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let member = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    client.join_team(&team_id, &member);

    // Mint tokens to members
    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&creator, &1000);
    sac.mint(&member, &1000);

    let amounts = vec![&env, 100, 200];
    client.create_bond(&team_id, &1, &token_addr, amounts);

    let bond = client.get_bond(&team_id, &1);
    assert_eq!(bond.team_id, team_id);
    assert_eq!(bond.puzzle_id, 1);
    assert_eq!(bond.total_bond, 300);
    assert!(bond.is_locked);
    assert!(!bond.is_resolved);
}

#[test]
#[should_panic(expected = "Bond already exists")]
fn test_create_bond_duplicate() {
    let env = Env::default();
    let (client, _, _, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&creator, &1000);

    let amounts = vec![&env, 100];
    client.create_bond(&team_id, &1, &token_addr, amounts);
    client.create_bond(&team_id, &1, &token_addr, amounts);
}

#[test]
#[should_panic(expected = "Amounts must match member count")]
fn test_create_bond_amount_mismatch() {
    let env = Env::default();
    let (client, _, _, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let member = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    client.join_team(&team_id, &member);

    let amounts = vec![&env, 100]; // Only one amount for two members
    client.create_bond(&team_id, &1, &token_addr, amounts);
}

#[test]
fn test_resolve_bond_success() {
    let env = Env::default();
    let (client, admin, reward_pool, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let member = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    client.join_team(&team_id, &member);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&creator, &1000);
    sac.mint(&member, &1000);
    sac.mint(&reward_pool, &1000);

    let amounts = vec![&env, 100, 200];
    client.create_bond(&team_id, &1, &token_addr, amounts);

    client.resolve_bond(&admin, &team_id, &1, true, &100);

    let bond = client.get_bond(&team_id, &1);
    assert!(bond.is_resolved);
    assert!(bond.success.unwrap());
    assert!(!bond.is_locked);
}

#[test]
fn test_resolve_bond_failure() {
    let env = Env::default();
    let (client, admin, reward_pool, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let member = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);
    client.join_team(&team_id, &member);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&creator, &1000);
    sac.mint(&member, &1000);

    let amounts = vec![&env, 100, 200];
    client.create_bond(&team_id, &1, &token_addr, amounts);

    client.resolve_bond(&admin, &team_id, &1, false, &0);

    let bond = client.get_bond(&team_id, &1);
    assert!(bond.is_resolved);
    assert!(!bond.success.unwrap());
    assert!(!bond.is_locked);
}

#[test]
#[should_panic(expected = "Already resolved")]
fn test_resolve_bond_twice() {
    let env = Env::default();
    let (client, admin, reward_pool, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&creator, &1000);
    sac.mint(&reward_pool, &1000);

    let amounts = vec![&env, 100];
    client.create_bond(&team_id, &1, &token_addr, amounts);

    client.resolve_bond(&admin, &team_id, &1, true, &100);
    client.resolve_bond(&admin, &team_id, &1, true, &100);
}

#[test]
#[should_panic(expected = "Admin only")]
fn test_unauthorized_resolve() {
    let env = Env::default();
    let (client, _, _, token_client) = setup_coop_bond(&env);
    let token_addr = token_client.address;

    let creator = Address::generate(&env);
    let unauthorized = Address::generate(&env);
    let name = String::from_str(&env, "TestTeam");

    let team_id = client.create_team(&creator, &name);

    let sac = StellarAssetClient::new(&env, &token_addr);
    sac.mint(&creator, &1000);

    let amounts = vec![&env, 100];
    client.create_bond(&team_id, &1, &token_addr, amounts);

    client.resolve_bond(&unauthorized, &team_id, &1, true, &100);
}
