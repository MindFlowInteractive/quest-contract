#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env, Symbol, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Allowance(Address, Address, Address), // owner, spender, token
    OwnerAllowances(Address),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllowanceKey {
    pub spender: Address,
    pub token: Address,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AllowanceEntry {
    pub owner: Address,
    pub spender: Address,
    pub token: Address,
    pub amount: i128,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum AllowanceError {
    NegativeAmount = 1,
    AllowanceNotFound = 2,
    InsufficientAllowance = 3,
    InvalidAmount = 4,
}

const ALLOW_SET: Symbol = symbol_short!("allowset");
const ALLOW_REV: Symbol = symbol_short!("allowrev");
const ALLOW_SPN: Symbol = symbol_short!("allowspn");

#[contract]
pub struct AllowanceManagerContract;

#[contractimpl]
impl AllowanceManagerContract {
    /// Records/grants an allowance a player gives to a spender contract.
    pub fn grant_allowance(
        env: Env,
        owner: Address,
        spender: Address,
        token: Address,
        amount: i128,
    ) -> Result<(), AllowanceError> {
        owner.require_auth();
        if amount < 0 {
            return Err(AllowanceError::NegativeAmount);
        }
        if amount == 0 {
            return Err(AllowanceError::InvalidAmount);
        }

        let key = DataKey::Allowance(owner.clone(), spender.clone(), token.clone());
        let existed = env.storage().persistent().has(&key);
        env.storage().persistent().set(&key, &amount);

        if !existed {
            let list_key = DataKey::OwnerAllowances(owner.clone());
            let mut list: Vec<AllowanceKey> = env
                .storage()
                .persistent()
                .get(&list_key)
                .unwrap_or(Vec::new(&env));
            list.push_back(AllowanceKey {
                spender: spender.clone(),
                token: token.clone(),
            });
            env.storage().persistent().set(&list_key, &list);
        }

        env.events()
            .publish((ALLOW_SET, owner, spender, token), amount);
        Ok(())
    }

    /// Revokes a spending allowance. Revoked allowances cannot be spent.
    pub fn revoke_allowance(
        env: Env,
        owner: Address,
        spender: Address,
        token: Address,
    ) -> Result<(), AllowanceError> {
        owner.require_auth();
        let key = DataKey::Allowance(owner.clone(), spender.clone(), token.clone());
        if !env.storage().persistent().has(&key) {
            return Err(AllowanceError::AllowanceNotFound);
        }
        env.storage().persistent().remove(&key);

        let list_key = DataKey::OwnerAllowances(owner.clone());
        let list: Vec<AllowanceKey> = env
            .storage()
            .persistent()
            .get(&list_key)
            .unwrap_or(Vec::new(&env));
        let mut next: Vec<AllowanceKey> = Vec::new(&env);
        let mut i = 0;
        while i < list.len() {
            let item = list.get(i).unwrap();
            if !(item.spender == spender && item.token == token) {
                next.push_back(item);
            }
            i += 1;
        }
        env.storage().persistent().set(&list_key, &next);

        env.events().publish((ALLOW_REV, owner, spender, token), ());
        Ok(())
    }

    /// Records spend against an allowance when a spender contract uses it.
    pub fn record_spend(
        env: Env,
        owner: Address,
        spender: Address,
        token: Address,
        amount: i128,
    ) -> Result<i128, AllowanceError> {
        spender.require_auth();
        if amount <= 0 {
            return Err(AllowanceError::InvalidAmount);
        }
        let key = DataKey::Allowance(owner.clone(), spender.clone(), token.clone());
        let current: i128 = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(AllowanceError::AllowanceNotFound)?;
        if amount > current {
            return Err(AllowanceError::InsufficientAllowance);
        }
        let remaining = current - amount;
        if remaining == 0 {
            // Remove exhausted allowance but keep owner history entry cleanup consistent.
            env.storage().persistent().remove(&key);
            let list_key = DataKey::OwnerAllowances(owner.clone());
            let list: Vec<AllowanceKey> = env.storage().persistent().get(&list_key).unwrap_or(Vec::new(&env));
            let mut next: Vec<AllowanceKey> = Vec::new(&env);
            let mut i = 0;
            while i < list.len() {
                let item = list.get(i).unwrap();
                if !(item.spender == spender && item.token == token) {
                    next.push_back(item);
                }
                i += 1;
            }
            env.storage().persistent().set(&list_key, &next);
        } else {
            env.storage().persistent().set(&key, &remaining);
        }

        env.events()
            .publish((ALLOW_SPN, owner, spender, token), (amount, remaining));
        Ok(remaining)
    }

    pub fn get_allowance(env: Env, owner: Address, spender: Address, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Allowance(owner, spender, token))
            .unwrap_or(0)
    }

    /// Lists active allowances for an owner.
    pub fn list_allowances(env: Env, owner: Address) -> Vec<AllowanceEntry> {
        let list_key = DataKey::OwnerAllowances(owner.clone());
        let list: Vec<AllowanceKey> = env
            .storage()
            .persistent()
            .get(&list_key)
            .unwrap_or(Vec::new(&env));
        let mut out: Vec<AllowanceEntry> = Vec::new(&env);
        let mut i = 0;
        while i < list.len() {
            let item = list.get(i).unwrap();
            let amount: i128 = env
                .storage()
                .persistent()
                .get(&DataKey::Allowance(owner.clone(), item.spender.clone(), item.token.clone()))
                .unwrap_or(0);
            if amount > 0 {
                out.push_back(AllowanceEntry {
                    owner: owner.clone(),
                    spender: item.spender,
                    token: item.token,
                    amount,
                });
            }
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod test;
