#![cfg(test)]

use super::*;
use soroban_sdk::{symbol_short, testutils::{Address as _, Ledger}, Env};

#[test]
fn snapshot_weighted_single_vote_and_close() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.timestamp = 10);
    let admin = Address::generate(&env);
    let voter_a = Address::generate(&env);
    let voter_b = Address::generate(&env);
    let contract_id = env.register_contract(None, CommunityPollContract);
    let client = CommunityPollContractClient::new(&env, &contract_id);
    client.initialize(&admin);

    let mut options = Vec::new(&env);
    options.push_back(symbol_short!("theme_a"));
    options.push_back(symbol_short!("theme_b"));
    client.create_poll(&admin, &1, &options, &100, &200);

    client.record_snapshot(&admin, &1, &voter_a, &50);
    client.record_snapshot(&admin, &1, &voter_b, &10);

    env.ledger().with_mut(|l| l.timestamp = 100);
    client.vote(&voter_a, &1, &0);
    client.vote(&voter_b, &1, &1);

    // one vote per address
    let res = client.try_vote(&voter_a, &1, &1);
    assert_eq!(res, Err(Ok(PollError::AlreadyVoted)));

    // cannot close before end
    let early = client.try_close_poll(&1);
    assert_eq!(early, Err(Ok(PollError::PollNotEnded)));

    env.ledger().with_mut(|l| l.timestamp = 200);
    let tally = client.close_poll(&1);
    assert_eq!(tally.get(0).unwrap(), 50);
    assert_eq!(tally.get(1).unwrap(), 10);
}

#[test]
fn rejects_votes_outside_window_and_missing_snapshot() {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().with_mut(|l| l.timestamp = 10);
    let admin = Address::generate(&env);
    let voter = Address::generate(&env);
    let contract_id = env.register_contract(None, CommunityPollContract);
    let client = CommunityPollContractClient::new(&env, &contract_id);
    client.initialize(&admin);

    let mut options = Vec::new(&env);
    options.push_back(symbol_short!("yes"));
    options.push_back(symbol_short!("no"));
    client.create_poll(&admin, &2, &options, &100, &200);

    // before start
    let early = client.try_vote(&voter, &2, &0);
    assert_eq!(early, Err(Ok(PollError::PollNotOpen)));

    env.ledger().with_mut(|l| l.timestamp = 100);
    let no_snap = client.try_vote(&voter, &2, &0);
    assert_eq!(no_snap, Err(Ok(PollError::SnapshotMissing)));

    // snapshot must be recorded before voting starts
    env.ledger().with_mut(|l| l.timestamp = 50);
    // no snapshot recorded; set time to start and confirm rejection
    env.ledger().with_mut(|l| l.timestamp = 100);
    let no_snap = client.try_vote(&voter, &2, &0);
    assert_eq!(no_snap, Err(Ok(PollError::SnapshotMissing)));

    // record_snapshot after start is rejected
    let late = client.try_record_snapshot(&admin, &2, &voter, &5);
    assert_eq!(late, Err(Ok(PollError::SnapshotTooLate)));
}
