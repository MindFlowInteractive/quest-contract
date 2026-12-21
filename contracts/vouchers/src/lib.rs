#![no_std]

use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, Address, Env, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Voucher {
    pub amount: u64,
    pub expiry_ledger: u32,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Admin,
    Holder(Address),
}

#[contract]
pub struct VouchersContract;

#[contractimpl]
impl VouchersContract {
    pub fn initialize(env: Env, admin: Address) {
        admin.require_auth();
        if env.storage().instance().has(&DataKey::Admin) {
            panic!("already initialized");
        }
        env.storage().instance().set(&DataKey::Admin, &admin);
    }

    pub fn issue_voucher(
        env: Env,
        admin: Address,
        holder: Address,
        amount: u64,
        expiry_ledger: u32,
    ) {
        admin.require_auth();
        Self::require_admin(&env, &admin);
        if amount == 0 {
            panic!("amount must be greater than zero");
        }
        if expiry_ledger < env.ledger().sequence() {
            panic!("expiry ledger is in the past");
        }

        let key = DataKey::Holder(holder.clone());
        let mut vouchers: Vec<Voucher> = env
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or(Vec::new(&env));
        vouchers.push_back(Voucher {
            amount,
            expiry_ledger,
        });
        env.storage().persistent().set(&key, &vouchers);

        env.events()
            .publish((symbol_short!("issued"), holder), (amount, expiry_ledger));
    }

    /// Returns only credit from vouchers whose expiry ledger has not passed.
    pub fn balance(env: Env, holder: Address) -> u64 {
        let current_ledger = env.ledger().sequence();
        Self::vouchers(env, holder)
            .iter()
            .filter(|voucher| current_ledger <= voucher.expiry_ledger)
            .map(|voucher| voucher.amount)
            .sum()
    }

    /// Returns all issued vouchers for a holder, including expired vouchers.
    pub fn vouchers(env: Env, holder: Address) -> Vec<Voucher> {
        env.storage()
            .persistent()
            .get(&DataKey::Holder(holder))
            .unwrap_or(Vec::new(&env))
    }

    fn require_admin(env: &Env, admin: &Address) {
        let stored_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .expect("not initialized");
        if stored_admin != *admin {
            panic!("admin only");
        }
    }
}

#[cfg(test)]
mod tests;
