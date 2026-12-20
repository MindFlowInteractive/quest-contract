#![no_std]

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, symbol_short, Address, Env, Symbol, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    Admin,
    Poll(u32),
    Snapshot(u32, Address),
    Voted(u32, Address),
    Tally(u32),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Poll {
    pub id: u32,
    pub creator: Address,
    pub options: Vec<Symbol>,
    pub start: u64,
    pub end: u64,
    pub closed: bool,
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum PollError {
    AlreadyInitialized = 1,
    NotInitialized = 2,
    Unauthorized = 3,
    PollExists = 4,
    PollNotFound = 5,
    InvalidWindow = 6,
    InvalidOption = 7,
    PollNotOpen = 8,
    AlreadyVoted = 9,
    SnapshotMissing = 10,
    PollNotEnded = 11,
    AlreadyClosed = 12,
    SnapshotTooLate = 13,
    EmptyOptions = 14,
}

const POLL_CREATED: Symbol = symbol_short!("poll_new");
const SNAPSHOT_SET: Symbol = symbol_short!("snap_set");
const VOTED: Symbol = symbol_short!("voted");
const POLL_CLOSED: Symbol = symbol_short!("poll_cls");

#[contract]
pub struct CommunityPollContract;

#[contractimpl]
impl CommunityPollContract {
    pub fn initialize(env: Env, admin: Address) -> Result<(), PollError> {
        if env.storage().instance().has(&DataKey::Admin) {
            return Err(PollError::AlreadyInitialized);
        }
        admin.require_auth();
        env.storage().instance().set(&DataKey::Admin, &admin);
        Ok(())
    }

    /// Creates a poll with options and a voting window.
    pub fn create_poll(
        env: Env,
        creator: Address,
        poll_id: u32,
        options: Vec<Symbol>,
        start: u64,
        end: u64,
    ) -> Result<(), PollError> {
        let admin: Address = env.storage().instance().get(&DataKey::Admin).ok_or(PollError::NotInitialized)?;
        creator.require_auth();
        if creator != admin {
            return Err(PollError::Unauthorized);
        }
        if options.len() == 0 {
            return Err(PollError::EmptyOptions);
        }
        if end <= start {
            return Err(PollError::InvalidWindow);
        }
        let key = DataKey::Poll(poll_id);
        if env.storage().persistent().has(&key) {
            return Err(PollError::PollExists);
        }
        let poll = Poll { id: poll_id, creator: creator.clone(), options: options.clone(), start, end, closed: false };
        env.storage().persistent().set(&key, &poll);
        let mut tally: Vec<i128> = Vec::new(&env);
        let mut i = 0;
        while i < options.len() {
            tally.push_back(0);
            i += 1;
        }
        env.storage().persistent().set(&DataKey::Tally(poll_id), &tally);
        env.events().publish((POLL_CREATED, poll_id), (creator, start, end));
        Ok(())
    }

    /// Records a voter's snapshot balance at poll start. Admin-only, before voting starts.
    pub fn record_snapshot(
        env: Env,
        admin: Address,
        poll_id: u32,
        voter: Address,
        balance: i128,
    ) -> Result<(), PollError> {
        let stored_admin: Address = env.storage().instance().get(&DataKey::Admin).ok_or(PollError::NotInitialized)?;
        admin.require_auth();
        if admin != stored_admin {
            return Err(PollError::Unauthorized);
        }
        let poll: Poll = env.storage().persistent().get(&DataKey::Poll(poll_id)).ok_or(PollError::PollNotFound)?;
        if env.ledger().timestamp() >= poll.start {
            return Err(PollError::SnapshotTooLate);
        }
        let snap = if balance < 0 { 0 } else { balance };
        env.storage().persistent().set(&DataKey::Snapshot(poll_id, voter.clone()), &snap);
        env.events().publish((SNAPSHOT_SET, poll_id), (voter, snap));
        Ok(())
    }

    /// Votes once per address. Weight is the snapshot balance taken at poll start.
    pub fn vote(env: Env, voter: Address, poll_id: u32, option_index: u32) -> Result<(), PollError> {
        voter.require_auth();
        let poll: Poll = env.storage().persistent().get(&DataKey::Poll(poll_id)).ok_or(PollError::PollNotFound)?;
        let now = env.ledger().timestamp();
        if now < poll.start || now >= poll.end || poll.closed {
            return Err(PollError::PollNotOpen);
        }
        if option_index >= poll.options.len() {
            return Err(PollError::InvalidOption);
        }
        let voted_key = DataKey::Voted(poll_id, voter.clone());
        if env.storage().persistent().has(&voted_key) {
            return Err(PollError::AlreadyVoted);
        }
        let weight: i128 = env
            .storage()
            .persistent()
            .get(&DataKey::Snapshot(poll_id, voter.clone()))
            .ok_or(PollError::SnapshotMissing)?;

        let mut tally: Vec<i128> = env.storage().persistent().get(&DataKey::Tally(poll_id)).ok_or(PollError::PollNotFound)?;
        let current = tally.get(option_index).unwrap_or(0);
        tally.set(option_index, current + weight);
        env.storage().persistent().set(&DataKey::Tally(poll_id), &tally);
        env.storage().persistent().set(&voted_key, &true);

        env.events().publish((VOTED, poll_id), (voter, option_index, weight));
        Ok(())
    }

    /// Publishes final tally after the voting window closes.
    pub fn close_poll(env: Env, poll_id: u32) -> Result<Vec<i128>, PollError> {
        let mut poll: Poll = env.storage().persistent().get(&DataKey::Poll(poll_id)).ok_or(PollError::PollNotFound)?;
        if poll.closed {
            return Err(PollError::AlreadyClosed);
        }
        if env.ledger().timestamp() < poll.end {
            return Err(PollError::PollNotEnded);
        }
        poll.closed = true;
        env.storage().persistent().set(&DataKey::Poll(poll_id), &poll);
        let tally: Vec<i128> = env.storage().persistent().get(&DataKey::Tally(poll_id)).ok_or(PollError::PollNotFound)?;
        env.events().publish((POLL_CLOSED, poll_id), tally.clone());
        Ok(tally)
    }

    pub fn get_poll(env: Env, poll_id: u32) -> Option<Poll> {
        env.storage().persistent().get(&DataKey::Poll(poll_id))
    }

    pub fn get_tally(env: Env, poll_id: u32) -> Option<Vec<i128>> {
        env.storage().persistent().get(&DataKey::Tally(poll_id))
    }

    pub fn has_voted(env: Env, poll_id: u32, voter: Address) -> bool {
        env.storage().persistent().has(&DataKey::Voted(poll_id, voter))
    }
}

#[cfg(test)]
mod test;
