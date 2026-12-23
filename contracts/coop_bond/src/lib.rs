#![no_std]

use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, token, Address, Env, Vec};

#[cfg(test)]
mod test;

#[contracttype]
#[derive(Clone, Debug)]
pub enum DataKey {
    Config,
    Team(u64),
    TeamCounter,
    PuzzleBond(u64, u64), // (team_id, puzzle_id)
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct Config {
    pub admin: Address,
    pub reward_pool: Address,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct Team {
    pub id: u64,
    pub name: String,
    pub members: Vec<Address>,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct MemberDeposit {
    pub member: Address,
    pub amount: i128,
    pub token: Address,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct PuzzleBond {
    pub team_id: u64,
    pub puzzle_id: u64,
    pub total_bond: i128,
    pub token: Address,
    pub member_deposits: Vec<MemberDeposit>,
    pub is_locked: bool,
    pub is_resolved: bool,
    pub resolved_at: Option<u64>,
    pub success: Option<bool>,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct TeamCreatedEvent {
    pub team_id: u64,
    pub name: String,
    pub creator: Address,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct MemberJoinedEvent {
    pub team_id: u64,
    pub member: Address,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct BondCreatedEvent {
    pub team_id: u64,
    pub puzzle_id: u64,
    pub token: Address,
    pub total_bond: i128,
}

#[contracttype]
#[derive(Clone, Debug)]
pub struct BondResolvedEvent {
    pub team_id: u64,
    pub puzzle_id: u64,
    pub success: bool,
}

#[contract]
pub struct CoopBondContract;

#[contractimpl]
impl CoopBondContract {
    pub fn initialize(env: Env, admin: Address, reward_pool: Address) {
        admin.require_auth();

        if env.storage().persistent().has(&DataKey::Config) {
            panic!("Already initialized");
        }

        let config = Config {
            admin: admin.clone(),
            reward_pool,
        };

        env.storage().persistent().set(&DataKey::Config, &config);
        env.storage().persistent().set(&DataKey::TeamCounter, &0u64);
    }

    pub fn create_team(env: Env, creator: Address, name: String) -> u64 {
        creator.require_auth();

        let mut counter: u64 = env
            .storage()
            .persistent()
            .get(&DataKey::TeamCounter)
            .unwrap();
        counter += 1;

        let mut members = Vec::new(&env);
        members.push_back(creator.clone());

        let team = Team {
            id: counter,
            name: name.clone(),
            members,
            created_at: env.ledger().timestamp(),
        };

        env.storage().persistent().set(&DataKey::Team(counter), &team);
        env.storage().persistent().set(&DataKey::TeamCounter, &counter);

        env.events().publish(
            (symbol_short!("team_created"),),
            TeamCreatedEvent {
                team_id: counter,
                name,
                creator,
            },
        );

        counter
    }

    pub fn join_team(env: Env, team_id: u64, member: Address) {
        member.require_auth();

        let mut team = Self::get_team(env.clone(), team_id);

        // Check if already a member
        let mut i = 0u32;
        while i < team.members.len() {
            if team.members.get(i).unwrap() == member {
                panic!("Already a member");
            }
            i += 1;
        }

        team.members.push_back(member);
        env.storage().persistent().set(&DataKey::Team(team_id), &team);

        env.events().publish(
            (symbol_short!("member_joined"),),
            MemberJoinedEvent { team_id, member },
        );
    }

    pub fn get_team(env: Env, team_id: u64) -> Team {
        env.storage()
            .persistent()
            .get(&DataKey::Team(team_id))
            .unwrap_or_else(|| panic!("Team not found"))
    }

    pub fn create_bond(
        env: Env,
        team_id: u64,
        puzzle_id: u64,
        token: Address,
        amounts: Vec<i128>,
    ) {
        let team = Self::get_team(env.clone(), team_id);

        if team.members.len() != amounts.len() {
            panic!("Amounts must match member count");
        }

        let bond_key = DataKey::PuzzleBond(team_id, puzzle_id);
        if env.storage().persistent().has(&bond_key) {
            panic!("Bond already exists");
        }

        let mut member_deposits = Vec::new(&env);
        let mut total_bond = 0i128;

        let mut i = 0u32;
        while i < team.members.len() {
            let member = team.members.get(i).unwrap();
            let amount = amounts.get(i).unwrap();

            if *amount <= 0 {
                panic!("Amount must be positive");
            }

            member_deposits.push_back(MemberDeposit {
                member: member.clone(),
                amount: *amount,
                token: token.clone(),
            });

            total_bond += amount;

            // Transfer tokens from member to contract
            let token_client = token::Client::new(&env, &token);
            token_client.transfer(member, &env.current_contract_address(), amount);

            i += 1;
        }

        let bond = PuzzleBond {
            team_id,
            puzzle_id,
            total_bond,
            token,
            member_deposits,
            is_locked: true,
            is_resolved: false,
            resolved_at: None,
            success: None,
            created_at: env.ledger().timestamp(),
        };

        env.storage().persistent().set(&bond_key, &bond);

        env.events().publish(
            (symbol_short!("bond_created"),),
            BondCreatedEvent {
                team_id,
                puzzle_id,
                token: bond.token,
                total_bond,
            },
        );
    }

    pub fn get_bond(env: Env, team_id: u64, puzzle_id: u64) -> PuzzleBond {
        env.storage()
            .persistent()
            .get(&DataKey::PuzzleBond(team_id, puzzle_id))
            .unwrap_or_else(|| panic!("Bond not found"))
    }

    pub fn resolve_bond(
        env: Env,
        admin: Address,
        team_id: u64,
        puzzle_id: u64,
        success: bool,
        bonus_amount: i128,
    ) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        let bond_key = DataKey::PuzzleBond(team_id, puzzle_id);
        let mut bond = Self::get_bond(env.clone(), team_id, puzzle_id);

        if bond.is_resolved {
            panic!("Already resolved");
        }

        if !bond.is_locked {
            panic!("Bond not locked");
        }

        let config = Self::get_config(env.clone());

        if success {
            // Return deposits plus bonus to members
            let token_client = token::Client::new(&env, &bond.token);

            // Transfer bonus from reward pool
            if bonus_amount > 0 {
                let reward_pool_client = token::Client::new(&env, &config.reward_pool);
                reward_pool_client.transfer(
                    &config.reward_pool,
                    &env.current_contract_address(),
                    &bonus_amount,
                );
            }

            let total_to_distribute = bond.total_bond + bonus_amount;
            let member_count = bond.member_deposits.len() as i128;
            let share_per_member = total_to_distribute / member_count;

            let mut i = 0u32;
            while i < bond.member_deposits.len() {
                let deposit = bond.member_deposits.get(i).unwrap();
                token_client.transfer(
                    &env.current_contract_address(),
                    &deposit.member,
                    &share_per_member,
                );
                i += 1;
            }

            bond.success = Some(true);
        } else {
            // Split forfeited bond: 50% to reward pool, 50% returned proportionally to members
            let token_client = token::Client::new(&env, &bond.token);
            let reward_pool_share = bond.total_bond / 2;
            let member_share = bond.total_bond - reward_pool_share;

            // Transfer to reward pool
            token_client.transfer(
                &env.current_contract_address(),
                &config.reward_pool,
                &reward_pool_share,
            );

            // Return proportionally to members
            let mut i = 0u32;
            while i < bond.member_deposits.len() {
                let deposit = bond.member_deposits.get(i).unwrap();
                let proportion = deposit.amount * member_share / bond.total_bond;
                token_client.transfer(
                    &env.current_contract_address(),
                    &deposit.member,
                    &proportion,
                );
                i += 1;
            }

            bond.success = Some(false);
        }

        bond.is_resolved = true;
        bond.is_locked = false;
        bond.resolved_at = Some(env.ledger().timestamp());

        env.storage().persistent().set(&bond_key, &bond);

        env.events().publish(
            (symbol_short!("bond_resolved"),),
            BondResolvedEvent {
                team_id,
                puzzle_id,
                success,
            },
        );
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
