#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Bytes, BytesN, Env, Symbol};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Admin,
    Anchor(u64),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Anchor {
    pub puzzle_id: u64,
    pub answer_hash: BytesN<32>,
    pub stored_by: Address,
    pub stored_at: u64,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum VerificationAnchorError {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    AnchorAlreadyExists = 4,
    AnchorNotFound = 5,
}

const ANCHOR_STORED: Symbol = symbol_short!("anchored");

#[contract]
pub struct VerificationAnchorContract;

#[contractimpl]
impl VerificationAnchorContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), VerificationAnchorError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(VerificationAnchorError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        Ok(())
    }

    /// Stores a SHA-256 answer hash for a puzzle. Admin-only and immutable once set.
    pub fn store_hash(
        env: Env,
        admin: Address,
        puzzle_id: u64,
        answer_hash: BytesN<32>,
    ) -> Result<(), VerificationAnchorError> {
        let stored_admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .ok_or(VerificationAnchorError::NotInitialized)?;
        admin.require_auth();
        if admin != stored_admin {
            return Err(VerificationAnchorError::Unauthorized);
        }

        let key = DataKey::Anchor(puzzle_id);
        if env.storage().persistent().has(&key) {
            return Err(VerificationAnchorError::AnchorAlreadyExists);
        }

        let anchor = Anchor {
            puzzle_id,
            answer_hash: answer_hash.clone(),
            stored_by: admin.clone(),
            stored_at: env.ledger().timestamp(),
        };
        env.storage().persistent().set(&key, &anchor);
        env.events()
            .publish((ANCHOR_STORED, puzzle_id), (admin, answer_hash));
        Ok(())
    }

    pub fn get_anchor(env: Env, puzzle_id: u64) -> Option<Anchor> {
        env.storage().persistent().get(&DataKey::Anchor(puzzle_id))
    }

    /// Hashes the provided answer bytes and compares to the anchored hash.
    pub fn verify_answer(env: Env, puzzle_id: u64, answer: Bytes) -> bool {
        let Some(anchor) = Self::get_anchor(env.clone(), puzzle_id) else {
            return false;
        };
        let digest: BytesN<32> = env.crypto().sha256(&answer).into();
        digest == anchor.answer_hash
    }
}

#[cfg(test)]
mod test;
