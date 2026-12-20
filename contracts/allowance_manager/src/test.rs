#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, Env};

#[test]
fn grant_list_revoke_and_spend() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, AllowanceManagerContract);
    let client = AllowanceManagerContractClient::new(&env, &contract_id);

    let owner = Address::generate(&env);
    let spender = Address::generate(&env);
    let token = Address::generate(&env);

    client.grant_allowance(&owner, &spender, &token, &100);
    assert_eq!(client.get_allowance(&owner, &spender, &token), 100);
    let listed = client.list_allowances(&owner);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed.get(0).unwrap().amount, 100);

    let remaining = client.record_spend(&owner, &spender, &token, &40);
    assert_eq!(remaining, 60);
    assert_eq!(client.get_allowance(&owner, &spender, &token), 60);

    client.revoke_allowance(&owner, &spender, &token);
    assert_eq!(client.get_allowance(&owner, &spender, &token), 0);
    let listed = client.list_allowances(&owner);
    assert_eq!(listed.len(), 0);
}

#[test]
fn revoked_or_missing_allowance_cannot_be_spent() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, AllowanceManagerContract);
    let client = AllowanceManagerContractClient::new(&env, &contract_id);
    let owner = Address::generate(&env);
    let spender = Address::generate(&env);
    let token = Address::generate(&env);

    let res = client.try_record_spend(&owner, &spender, &token, &1);
    assert_eq!(res, Err(Ok(AllowanceError::AllowanceNotFound)));
}

#[test]
fn negative_or_zero_amount_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register_contract(None, AllowanceManagerContract);
    let client = AllowanceManagerContractClient::new(&env, &contract_id);
    let owner = Address::generate(&env);
    let spender = Address::generate(&env);
    let token = Address::generate(&env);

    assert_eq!(client.try_grant_allowance(&owner, &spender, &token, &-1), Err(Ok(AllowanceError::NegativeAmount)));
    assert_eq!(client.try_grant_allowance(&owner, &spender, &token, &0), Err(Ok(AllowanceError::InvalidAmount)));
}
