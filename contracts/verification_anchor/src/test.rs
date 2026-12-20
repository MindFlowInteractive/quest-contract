#![cfg(test)]

use super::*;
use soroban_sdk::{testutils::Address as _, Bytes, Env};

#[test]
fn stores_and_verifies_hash() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, VerificationAnchorContract);
    let client = VerificationAnchorContractClient::new(&env, &contract_id);

    client.initialize(&admin);

    let answer = Bytes::from_slice(&env, b"correct-answer");
    let hash: BytesN<32> = env.crypto().sha256(&answer).into();
    client.store_hash(&admin, &7u64, &hash);

    let anchor = client.get_anchor(&7u64).unwrap();
    assert_eq!(anchor.puzzle_id, 7);
    assert_eq!(anchor.stored_by, admin);
    assert!(client.verify_answer(&7u64, &answer));

    let wrong = Bytes::from_slice(&env, b"wrong-answer");
    assert!(!client.verify_answer(&7u64, &wrong));
}

#[test]
fn cannot_overwrite_anchor() {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, VerificationAnchorContract);
    let client = VerificationAnchorContractClient::new(&env, &contract_id);
    client.initialize(&admin);

    let answer = Bytes::from_slice(&env, b"a");
    let hash: BytesN<32> = env.crypto().sha256(&answer).into();
    client.store_hash(&admin, &1u64, &hash);
    let res = client.try_store_hash(&admin, &1u64, &hash);
    assert_eq!(res, Err(Ok(VerificationAnchorError::AnchorAlreadyExists)));
}
