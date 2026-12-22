#![no_std]

use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, token, Address, Env};

#[cfg(test)]
mod test;

#[contracttype]
#[derive(Clone, Debug)]
pub enum DataKey {
    Config,
    Authorized(Address),
    FeeBalance(Address),
    WithdrawalProposal(u64),
    ProposalCounter,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct Config {
    pub admin: Address,
    pub withdrawal_delay: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct WithdrawalProposal {
    pub id: u64,
    pub token: Address,
    pub amount: i128,
    pub recipient: Address,
    pub proposed_at: u64,
    pub executable_at: u64,
    pub is_cancelled: bool,
    pub is_executed: bool,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct FeeReceivedEvent {
    pub from: Address,
    pub token: Address,
    pub amount: i128,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct WithdrawalProposedEvent {
    pub proposal_id: u64,
    pub token: Address,
    pub amount: i128,
    pub recipient: Address,
    pub executable_at: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct WithdrawalCancelledEvent {
    pub proposal_id: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct WithdrawalExecutedEvent {
    pub proposal_id: u64,
    pub token: Address,
    pub amount: i128,
    pub recipient: Address,
}

#[contract]
pub struct FeeAccumulatorContract;

#[contractimpl]
impl FeeAccumulatorContract {
    pub fn initialize(env: Env, admin: Address, withdrawal_delay: u64) {
        admin.require_auth();

        if env.storage().persistent().has(&DataKey::Config) {
            panic!("Already initialized");
        }

        if withdrawal_delay == 0 {
            panic!("Withdrawal delay must be positive");
        }

        let config = Config {
            admin: admin.clone(),
            withdrawal_delay,
        };

        env.storage().persistent().set(&DataKey::Config, &config);
        env.storage().persistent().set(&DataKey::ProposalCounter, &0u64);
    }

    pub fn add_authorized(env: Env, admin: Address, contract_address: Address) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        env.storage().persistent().set(&DataKey::Authorized(contract_address), &true);
    }

    pub fn remove_authorized(env: Env, admin: Address, contract_address: Address) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        env.storage().persistent().remove(&DataKey::Authorized(contract_address));
    }

    pub fn is_authorized(env: Env, contract_address: Address) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::Authorized(contract_address))
    }

    pub fn deposit_fee(env: Env, from: Address, token: Address, amount: i128) {
        from.require_auth();

        if !Self::is_authorized(env.clone(), from.clone()) {
            panic!("Unauthorized caller");
        }

        if amount <= 0 {
            panic!("Amount must be positive");
        }

        let current_balance = Self::get_fee_balance(env.clone(), token.clone());
        let new_balance = current_balance.checked_add(amount).unwrap();
        env.storage()
            .persistent()
            .set(&DataKey::FeeBalance(token.clone()), &new_balance);

        let token_client = token::Client::new(&env, &token);
        token_client.transfer(&from, &env.current_contract_address(), &amount);

        env.events().publish(
            (symbol_short!("fee_received"),),
            FeeReceivedEvent {
                from,
                token,
                amount,
            },
        );
    }

    pub fn get_fee_balance(env: Env, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::FeeBalance(token))
            .unwrap_or(0)
    }

    pub fn propose_withdrawal(
        env: Env,
        admin: Address,
        token: Address,
        amount: i128,
        recipient: Address,
    ) -> u64 {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        if amount <= 0 {
            panic!("Amount must be positive");
        }

        let current_balance = Self::get_fee_balance(env.clone(), token.clone());
        if amount > current_balance {
            panic!("Insufficient balance");
        }

        let config = Self::get_config(env.clone());
        let now = env.ledger().timestamp();
        let executable_at = now + config.withdrawal_delay;

        let mut counter: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::ProposalCounter)
            .unwrap();
        counter += 1;

        let proposal = WithdrawalProposal {
            id: counter,
            token: token.clone(),
            amount,
            recipient: recipient.clone(),
            proposed_at: now,
            executable_at,
            is_cancelled: false,
            is_executed: false,
        };

        env.storage()
            .persistent()
            .set(&DataKey::WithdrawalProposal(counter), &proposal);
        env.storage().persistent().set(&DataKey::ProposalCounter, &counter);

        env.events().publish(
            (symbol_short!("withdrawal_proposed"),),
            WithdrawalProposedEvent {
                proposal_id: counter,
                token,
                amount,
                recipient,
                executable_at,
            },
        );

        counter
    }

    pub fn cancel_withdrawal(env: Env, admin: Address, proposal_id: u64) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        let mut proposal = Self::get_proposal(env.clone(), proposal_id);

        if proposal.is_cancelled {
            panic!("Already cancelled");
        }

        if proposal.is_executed {
            panic!("Already executed");
        }

        proposal.is_cancelled = true;
        env.storage()
            .persistent()
            .set(&DataKey::WithdrawalProposal(proposal_id), &proposal);

        env.events().publish(
            (symbol_short!("withdrawal_cancelled"),),
            WithdrawalCancelledEvent { proposal_id },
        );
    }

    pub fn execute_withdrawal(env: Env, admin: Address, proposal_id: u64) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        let mut proposal = Self::get_proposal(env.clone(), proposal_id);

        if proposal.is_cancelled {
            panic!("Proposal is cancelled");
        }

        if proposal.is_executed {
            panic!("Already executed");
        }

        let now = env.ledger().timestamp();
        if now < proposal.executable_at {
            panic!("Delay period not elapsed");
        }

        let current_balance = Self::get_fee_balance(env.clone(), proposal.token.clone());
        if proposal.amount > current_balance {
            panic!("Insufficient balance at execution time");
        }

        let new_balance = current_balance - proposal.amount;
        env.storage()
            .persistent()
            .set(&DataKey::FeeBalance(proposal.token.clone()), &new_balance);

        let token_client = token::Client::new(&env, &proposal.token);
        token_client.transfer(
            &env.current_contract_address(),
            &proposal.recipient,
            &proposal.amount,
        );

        proposal.is_executed = true;
        env.storage()
            .persistent()
            .set(&DataKey::WithdrawalProposal(proposal_id), &proposal);

        env.events().publish(
            (symbol_short!("withdrawal_executed"),),
            WithdrawalExecutedEvent {
                proposal_id,
                token: proposal.token,
                amount: proposal.amount,
                recipient: proposal.recipient,
            },
        );
    }

    pub fn get_proposal(env: Env, proposal_id: u64) -> WithdrawalProposal {
        env.storage()
            .persistent()
            .get(&DataKey::WithdrawalProposal(proposal_id))
            .unwrap_or_else(|| panic!("Proposal not found"))
    }

    pub fn get_config(env: Env) -> Config {
        env.storage()
            .persistent()
            .get(&DataKey::Config)
            .unwrap_or_else(|| panic!("Not initialized"))
    }

    fn assert_admin(env: &Env, admin: &Address) {
        let config = Self::get_config(env.clone());
        if config.admin != *admin {
            panic!("Admin only");
        }
    }
}
