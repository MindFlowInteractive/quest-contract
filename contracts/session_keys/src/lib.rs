#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env, Symbol};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Session(Address, Address), // owner, session key
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionKey {
    pub owner: Address,
    pub session: Address,
    pub scope: Symbol,
    pub max_spend_per_action: i128,
    pub expires_ledger: u32,
    pub revoked: bool,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum SessionKeyError {
    SessionExists = 1,
    SessionNotFound = 2,
    SessionRevoked = 3,
    SessionExpired = 4,
    ScopeMismatch = 5,
    SpendLimitExceeded = 6,
    InvalidLimit = 7,
    InvalidExpiry = 8,
}

const SESSION_NEW: Symbol = symbol_short!("sess_new");
const SESSION_REV: Symbol = symbol_short!("sess_rev");
const SESSION_USE: Symbol = symbol_short!("sess_use");

#[contract]
pub struct SessionKeysContract;

#[contractimpl]
impl SessionKeysContract {
    /// Creates a temporary session key with limited scope and expiry. Owner-signed.
    pub fn create_session(
        env: Env,
        owner: Address,
        session: Address,
        scope: Symbol,
        max_spend_per_action: i128,
        expires_ledger: u32,
    ) -> Result<(), SessionKeyError> {
        owner.require_auth();
        if max_spend_per_action <= 0 {
            return Err(SessionKeyError::InvalidLimit);
        }
        if expires_ledger < env.ledger().sequence() {
            return Err(SessionKeyError::InvalidExpiry);
        }
        let key = DataKey::Session(owner.clone(), session.clone());
        if env.storage().persistent().has(&key) {
            return Err(SessionKeyError::SessionExists);
        }
        let record = SessionKey {
            owner: owner.clone(),
            session: session.clone(),
            scope: scope.clone(),
            max_spend_per_action,
            expires_ledger,
            revoked: false,
        };
        env.storage().persistent().set(&key, &record);
        env.events().publish((SESSION_NEW, owner, session), (scope, max_spend_per_action, expires_ledger));
        Ok(())
    }

    /// Revokes a session key immediately. Owner-only.
    pub fn revoke_session(env: Env, owner: Address, session: Address) -> Result<(), SessionKeyError> {
        owner.require_auth();
        let key = DataKey::Session(owner.clone(), session.clone());
        let mut record: SessionKey = env.storage().persistent().get(&key).ok_or(SessionKeyError::SessionNotFound)?;
        record.revoked = true;
        env.storage().persistent().set(&key, &record);
        env.events().publish((SESSION_REV, owner, session), ());
        Ok(())
    }

    /// Executes a session-scoped action. Enforces scope, expiry, and per-action spend limit.
    pub fn use_session(
        env: Env,
        owner: Address,
        session: Address,
        scope: Symbol,
        amount: i128,
    ) -> Result<(), SessionKeyError> {
        session.require_auth();
        let key = DataKey::Session(owner.clone(), session.clone());
        let record: SessionKey = env.storage().persistent().get(&key).ok_or(SessionKeyError::SessionNotFound)?;
        if record.revoked {
            return Err(SessionKeyError::SessionRevoked);
        }
        if env.ledger().sequence() > record.expires_ledger {
            return Err(SessionKeyError::SessionExpired);
        }
        if record.scope != scope {
            return Err(SessionKeyError::ScopeMismatch);
        }
        if amount < 0 || amount > record.max_spend_per_action {
            return Err(SessionKeyError::SpendLimitExceeded);
        }

        env.events().publish((SESSION_USE, owner, session), (scope, amount));
        Ok(())
    }

    pub fn get_session(env: Env, owner: Address, session: Address) -> Option<SessionKey> {
        env.storage().persistent().get(&DataKey::Session(owner, session))
    }
}

#[cfg(test)]
mod test;
