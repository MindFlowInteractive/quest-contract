#![cfg(test)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::{Client as TokenClient, StellarAssetClient},
    Address, Env,
};

// ─────────────────────────────────────────────────────────────────────────────
// TEST HELPERS
// ─────────────────────────────────────────────────────────────────────────────

/// Register a Stellar Asset Contract and return its address.
fn create_token(env: &Env, token_admin: &Address) -> Address {
    let sac = env.register_stellar_asset_contract_v2(token_admin.clone());
    sac.address()
}

/// Build and initialize a contract, returning (contract_id, admin, treasury, token_addr).
/// The admin is minted 1_000_000 units so it can fund vouchers immediately.
fn setup(env: &Env) -> (Address, Address, Address, Address) {
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);

    let admin = Address::generate(env);
    let treasury = Address::generate(env);
    let token_admin = Address::generate(env);

    let token_addr = create_token(env, &token_admin);
    StellarAssetClient::new(env, &token_addr).mint(&admin, &1_000_000);

    let contract_id = env.register_contract(None, VouchersContract);
    VouchersContractClient::new(env, &contract_id)
        .initialize(&admin, &token_addr, &treasury);

    (contract_id, admin, treasury, token_addr)
}

/// Advance the ledger clock by `delta` seconds.
fn advance(env: &Env, delta: u64) {
    env.ledger().set_timestamp(env.ledger().timestamp() + delta);
}

// ─────────────────────────────────────────────────────────────────────────────
// INITIALISATION
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_initialize_stores_config() {
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);

    let cfg = client.get_config();
    assert_eq!(cfg.token, token_addr);
    assert_eq!(cfg.treasury, treasury);
    assert_eq!(client.get_admin(), admin);
}

#[test]
#[should_panic(expected = "already initialized")]
fn test_initialize_twice_panics() {
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);

    client.initialize(&admin, &token_addr, &treasury);
}

// ─────────────────────────────────────────────────────────────────────────────
// ISSUANCE
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_issue_records_voucher_and_escrows_tokens() {
    let env = Env::default();
    let (contract_id, admin, _treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &500, &(now + 3_600));

    let vouchers = client.get_vouchers(&holder);
    assert_eq!(vouchers.len(), 1);
    assert_eq!(vouchers.get(0).unwrap().amount, 500);

    // Contract holds the escrowed tokens.
    assert_eq!(token.balance(&contract_id), 500);
    // Admin was debited.
    assert_eq!(token.balance(&admin), 1_000_000 - 500);
}

#[test]
#[should_panic(expected = "amount must be positive")]
fn test_issue_zero_amount_panics() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);

    client.issue(&admin, &holder, &0, &10_000);
}

#[test]
#[should_panic(expected = "expires_at must be in the future")]
fn test_issue_past_expiry_panics() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);

    // Ledger is at 1_000; expiry of 500 is in the past.
    client.issue(&admin, &holder, &100, &500);
}

#[test]
#[should_panic(expected = "admin only")]
fn test_issue_non_admin_panics() {
    let env = Env::default();
    let (contract_id, _admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let attacker = Address::generate(&env);
    let holder = Address::generate(&env);

    client.issue(&attacker, &holder, &100, &10_000);
}

// ─────────────────────────────────────────────────────────────────────────────
// BALANCE QUERIES
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_balance_counts_only_unexpired() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    client.issue(&admin, &holder, &200, &(now + 100)); // expires 1_100
    client.issue(&admin, &holder, &300, &(now + 10_000)); // expires 11_000

    // Both live.
    assert_eq!(client.balance(&holder), 500);
    assert_eq!(client.expired_balance(&holder), 0);

    // Advance past first expiry.
    advance(&env, 150); // now = 1_150

    assert_eq!(client.balance(&holder), 300);
    assert_eq!(client.expired_balance(&holder), 200);
}

// ─────────────────────────────────────────────────────────────────────────────
// REDEMPTION — OLDEST FIRST
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_redeem_full_single_voucher() {
    let env = Env::default();
    let (contract_id, admin, _treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &400, &(now + 5_000));

    let result = client.redeem(&holder, &400);

    assert_eq!(result.redeemed, 400);
    assert_eq!(result.vouchers_consumed, 1);
    assert_eq!(token.balance(&holder), 400);
    assert_eq!(client.get_vouchers(&holder).len(), 0);
}

#[test]
fn test_redeem_partial_voucher_leaves_remainder() {
    let env = Env::default();
    let (contract_id, admin, _treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &1_000, &(now + 5_000));

    let result = client.redeem(&holder, &300);

    assert_eq!(result.redeemed, 300);
    assert_eq!(result.vouchers_consumed, 1);

    let vouchers = client.get_vouchers(&holder);
    assert_eq!(vouchers.len(), 1);
    assert_eq!(vouchers.get(0).unwrap().amount, 700);
    assert_eq!(token.balance(&holder), 300);
}

#[test]
fn test_redeem_consumes_oldest_first() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    // Issue three vouchers at strictly increasing issued_at times.
    client.issue(&admin, &holder, &100, &(now + 10_000)); // oldest
    advance(&env, 1);
    client.issue(&admin, &holder, &200, &(now + 10_001)); // middle
    advance(&env, 1);
    client.issue(&admin, &holder, &300, &(now + 10_002)); // newest

    // 150 consumes oldest (100 fully) + partial of middle (50).
    let result = client.redeem(&holder, &150);
    assert_eq!(result.redeemed, 150);
    assert_eq!(result.vouchers_consumed, 2);

    let vouchers = client.get_vouchers(&holder);
    assert_eq!(vouchers.len(), 2);
    assert_eq!(vouchers.get(0).unwrap().amount, 150); // 200 − 50 consumed = 150 left
    assert_eq!(vouchers.get(1).unwrap().amount, 300); // newest untouched
}

#[test]
fn test_redeem_spans_multiple_vouchers_fully() {
    let env = Env::default();
    let (contract_id, admin, _treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &100, &(now + 10_000));
    client.issue(&admin, &holder, &200, &(now + 10_000));
    client.issue(&admin, &holder, &300, &(now + 10_000));

    let result = client.redeem(&holder, &600);
    assert_eq!(result.redeemed, 600);
    assert_eq!(result.vouchers_consumed, 3);
    assert_eq!(client.get_vouchers(&holder).len(), 0);
    assert_eq!(token.balance(&holder), 600);
}

#[test]
fn test_redeem_skips_expired_vouchers() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    client.issue(&admin, &holder, &500, &(now + 100)); // expires 1_100
    client.issue(&admin, &holder, &400, &(now + 10_000)); // live

    advance(&env, 200); // now = 1_200: first expired

    // 400 must come entirely from the live voucher.
    let result = client.redeem(&holder, &400);
    assert_eq!(result.redeemed, 400);
    assert_eq!(result.vouchers_consumed, 1);

    // The expired 500-unit voucher is still present (not redeemed, awaiting sweep).
    let vouchers = client.get_vouchers(&holder);
    assert_eq!(vouchers.len(), 1);
    assert_eq!(vouchers.get(0).unwrap().amount, 500);
}

// ─────────────────────────────────────────────────────────────────────────────
// REDEMPTION — REJECTION
// ─────────────────────────────────────────────────────────────────────────────

#[test]
#[should_panic(expected = "insufficient unexpired balance")]
fn test_redeem_beyond_unexpired_balance_panics() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &100, &(now + 5_000));
    client.redeem(&holder, &101);
}

#[test]
#[should_panic(expected = "insufficient unexpired balance")]
fn test_redeem_expired_value_is_not_redeemable() {
    let env = Env::default();
    let (contract_id, admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    client.issue(&admin, &holder, &1_000, &(now + 50)); // expires at 1_050
    advance(&env, 100); // now = 1_100 — voucher expired

    client.redeem(&holder, &1); // must panic
}

#[test]
#[should_panic(expected = "insufficient unexpired balance")]
fn test_redeem_no_vouchers_panics() {
    let env = Env::default();
    let (contract_id, _admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);

    client.redeem(&holder, &1);
}

#[test]
#[should_panic(expected = "amount must be positive")]
fn test_redeem_zero_amount_panics() {
    let env = Env::default();
    let (contract_id, _admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);

    client.redeem(&holder, &0);
}

// ─────────────────────────────────────────────────────────────────────────────
// EXPIRY SWEEP
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_sweep_moves_expired_value_to_treasury() {
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    client.issue(&admin, &holder, &300, &(now + 50)); // expires 1_050
    client.issue(&admin, &holder, &700, &(now + 10_000)); // live

    advance(&env, 100); // now = 1_100

    let result = client.sweep(&holder);

    assert_eq!(result.swept, 300);
    assert_eq!(result.vouchers_removed, 1);
    assert_eq!(token.balance(&treasury), 300);

    let vouchers = client.get_vouchers(&holder);
    assert_eq!(vouchers.len(), 1);
    assert_eq!(vouchers.get(0).unwrap().amount, 700);
}

#[test]
fn test_sweep_removes_all_expired() {
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    client.issue(&admin, &holder, &100, &(now + 10)); // expires 1_010
    client.issue(&admin, &holder, &200, &(now + 20)); // expires 1_020
    client.issue(&admin, &holder, &300, &(now + 30)); // expires 1_030

    advance(&env, 50); // now = 1_050 — all expired

    let result = client.sweep(&holder);

    assert_eq!(result.swept, 600);
    assert_eq!(result.vouchers_removed, 3);
    assert_eq!(token.balance(&treasury), 600);
    assert_eq!(client.get_vouchers(&holder).len(), 0);
}

#[test]
fn test_sweep_ignores_live_vouchers() {
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &500, &(now + 10_000));
    client.issue(&admin, &holder, &500, &(now + 20_000));

    let result = client.sweep(&holder);

    assert_eq!(result.swept, 0);
    assert_eq!(result.vouchers_removed, 0);
    assert_eq!(token.balance(&treasury), 0);
    assert_eq!(client.get_vouchers(&holder).len(), 2);
}

#[test]
fn test_sweep_is_permissionless() {
    // sweep() must succeed when called by any account — it has no require_auth.
    // We verify this by checking the contract doesn't panic when a stranger
    // triggers the sweep (mock_all_auths would satisfy any auth anyway, but
    // the important invariant is that the function itself does not gate on auth).
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();

    client.issue(&admin, &holder, &400, &(now + 10)); // expires 1_010
    advance(&env, 20); // now = 1_020

    let result = client.sweep(&holder);

    assert_eq!(result.swept, 400);
    assert_eq!(token.balance(&treasury), 400);
}

#[test]
fn test_sweep_no_vouchers_returns_zero() {
    let env = Env::default();
    let (contract_id, _admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let holder = Address::generate(&env);

    let result = client.sweep(&holder);
    assert_eq!(result.swept, 0);
    assert_eq!(result.vouchers_removed, 0);
}

// ─────────────────────────────────────────────────────────────────────────────
// INTERACTION: SWEEP THEN REDEEM
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_sweep_then_redeem_uses_live_balance_only() {
    let env = Env::default();
    let (contract_id, admin, treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    client.issue(&admin, &holder, &100, &(now + 50)); // expires 1_050
    client.issue(&admin, &holder, &200, &(now + 60)); // expires 1_060
    client.issue(&admin, &holder, &500, &(now + 10_000)); // live

    advance(&env, 100); // now = 1_100 — both short-lived expired

    let sweep = client.sweep(&holder);
    assert_eq!(sweep.swept, 300);

    // Only the 500-unit voucher remains.
    assert_eq!(client.balance(&holder), 500);

    let redeem = client.redeem(&holder, &200);
    assert_eq!(redeem.redeemed, 200);

    assert_eq!(token.balance(&holder), 200);
    assert_eq!(token.balance(&treasury), 300);

    let vouchers = client.get_vouchers(&holder);
    assert_eq!(vouchers.len(), 1);
    assert_eq!(vouchers.get(0).unwrap().amount, 300);
}

// ─────────────────────────────────────────────────────────────────────────────
// INTERACTION: REDEEM WITH INTERLEAVED EXPIRED VOUCHERS
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_redeem_with_expired_interleaved_uses_oldest_live_first() {
    let env = Env::default();
    let (contract_id, admin, _treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let token = TokenClient::new(&env, &token_addr);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp(); // 1_000

    // Slot 0: 100, short-lived (expires 1_010)
    // Slot 1: 200, long-lived
    // Slot 2: 300, short-lived (expires 1_020)
    // Slot 3: 400, long-lived
    client.issue(&admin, &holder, &100, &(now + 10));
    client.issue(&admin, &holder, &200, &(now + 10_000));
    client.issue(&admin, &holder, &300, &(now + 20));
    client.issue(&admin, &holder, &400, &(now + 10_000));

    advance(&env, 50); // now = 1_050 — slots 0 and 2 expired

    // Redeem 250 from live-only balance (slot 1 fully + 50 from slot 3).
    let result = client.redeem(&holder, &250);
    assert_eq!(result.redeemed, 250);
    assert_eq!(result.vouchers_consumed, 2);

    let vouchers = client.get_vouchers(&holder);
    // Expired entries remain; slot 1 consumed; slot 3 partially consumed.
    assert_eq!(vouchers.len(), 3);

    // The single remaining live voucher should hold 350.
    let now_ts = env.ledger().timestamp();
    let mut live_total: i128 = 0;
    for v in vouchers.iter() {
        if v.expires_at > now_ts {
            live_total += v.amount;
        }
    }
    assert_eq!(live_total, 350);
    assert_eq!(token.balance(&holder), 250);
}

// ─────────────────────────────────────────────────────────────────────────────
// ADMIN OPERATIONS
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_transfer_admin() {
    let env = Env::default();
    let (contract_id, admin, _treasury, token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let new_admin = Address::generate(&env);

    client.transfer_admin(&admin, &new_admin);

    assert_eq!(client.get_admin(), new_admin);

    // New admin can issue successfully.
    StellarAssetClient::new(&env, &token_addr).mint(&new_admin, &1_000);
    let holder = Address::generate(&env);
    let now = env.ledger().timestamp();
    client.issue(&new_admin, &holder, &100, &(now + 5_000));
    assert_eq!(client.balance(&holder), 100);
}

#[test]
#[should_panic(expected = "admin only")]
fn test_transfer_admin_non_admin_panics() {
    let env = Env::default();
    let (contract_id, _admin, _treasury, _token_addr) = setup(&env);
    let client = VouchersContractClient::new(&env, &contract_id);
    let attacker = Address::generate(&env);
    let new_admin = Address::generate(&env);

    client.transfer_admin(&attacker, &new_admin);
}
