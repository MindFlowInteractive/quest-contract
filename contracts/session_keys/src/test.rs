#![cfg(test)]

use super::*;
use soroban_sdk::{symbol_short, testutils::{Address as _, Ledger}, Env};

#[test]
fn session_allows_scoped_action_within_limits() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 10);
    let contract_id = env.register_contract(None, SessionKeysContract);
    let client = SessionKeysContractClient::new(&env, &contract_id);

    let owner = Address::generate(&env);
    let session = Address::generate(&env);
    let scope = symbol_short!("play");

    client.create_session(&owner, &session, &scope, &100, &20);
    client.use_session(&owner, &session, &scope, &50);

    // spend limit per action
    let over = client.try_use_session(&owner, &session, &scope, &101);
    assert_eq!(over, Err(Ok(SessionKeyError::SpendLimitExceeded)));

    // scope enforced
    let wrong_scope = client.try_use_session(&owner, &session, &symbol_short!("admin"), &10);
    assert_eq!(wrong_scope, Err(Ok(SessionKeyError::ScopeMismatch)));
}

#[test]
fn owner_can_revoke_and_expiry_blocks() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.sequence_number = 10);
    let contract_id = env.register_contract(None, SessionKeysContract);
    let client = SessionKeysContractClient::new(&env, &contract_id);
    let owner = Address::generate(&env);
    let session = Address::generate(&env);
    let scope = symbol_short!("play");

    client.create_session(&owner, &session, &scope, &100, &11);
    client.revoke_session(&owner, &session);
    let revoked = client.try_use_session(&owner, &session, &scope, &1);
    assert_eq!(revoked, Err(Ok(SessionKeyError::SessionRevoked)));

    // expiry
    let session2 = Address::generate(&env);
    client.create_session(&owner, &session2, &scope, &100, &11);
    env.ledger().with_mut(|l| l.sequence_number = 12);
    let expired = client.try_use_session(&owner, &session2, &scope, &1);
    assert_eq!(expired, Err(Ok(SessionKeyError::SessionExpired)));
}
