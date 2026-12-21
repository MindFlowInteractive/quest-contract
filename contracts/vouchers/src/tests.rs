#![cfg(test)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, Env,
};

struct Fixture {
    env: Env,
    admin: Address,
    holder: Address,
    other: Address,
    client: VouchersContractClient<'static>,
}

impl Fixture {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        env.ledger().with_mut(|ledger| ledger.sequence_number = 100);

        let admin = Address::generate(&env);
        let holder = Address::generate(&env);
        let other = Address::generate(&env);
        let contract = env.register_contract(None, VouchersContract);
        let client = VouchersContractClient::new(&env, &contract);
        client.initialize(&admin);

        Fixture {
            env,
            admin,
            holder,
            other,
            client,
        }
    }
}

#[test]
fn issues_vouchers_to_the_requested_holder() {
    let f = Fixture::new();

    f.client.issue_voucher(&f.admin, &f.holder, &25, &110);

    assert_eq!(f.client.balance(&f.holder), 25);
    assert_eq!(f.client.balance(&f.other), 0);
    assert_eq!(
        f.client.vouchers(&f.holder),
        soroban_sdk::vec![
            &f.env,
            Voucher {
                amount: 25,
                expiry_ledger: 110,
            }
        ]
    );
}

#[test]
fn balance_excludes_vouchers_after_their_expiry_ledger() {
    let f = Fixture::new();
    f.client.issue_voucher(&f.admin, &f.holder, &25, &110);
    f.client.issue_voucher(&f.admin, &f.holder, &10, &120);

    f.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number = 111);

    assert_eq!(f.client.balance(&f.holder), 10);
    assert_eq!(f.client.vouchers(&f.holder).len(), 2);
}

#[test]
fn expiry_ledger_remains_valid_through_that_ledger() {
    let f = Fixture::new();
    f.client.issue_voucher(&f.admin, &f.holder, &25, &110);

    f.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number = 110);
    assert_eq!(f.client.balance(&f.holder), 25);

    f.env
        .ledger()
        .with_mut(|ledger| ledger.sequence_number = 111);
    assert_eq!(f.client.balance(&f.holder), 0);
}

#[test]
fn only_the_admin_can_issue_vouchers() {
    let f = Fixture::new();
    assert!(f
        .client
        .try_issue_voucher(&f.other, &f.holder, &25, &110)
        .is_err());
}

#[test]
fn rejects_zero_amount_and_past_expiry() {
    let f = Fixture::new();
    assert!(f
        .client
        .try_issue_voucher(&f.admin, &f.holder, &0, &110)
        .is_err());
    assert!(f
        .client
        .try_issue_voucher(&f.admin, &f.holder, &25, &99)
        .is_err());
}
