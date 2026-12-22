#![no_std]

#[cfg(test)]
mod test;

use soroban_sdk::{contract, contractimpl, contracttype, symbol_short, token, Address, Env, Vec};

// ─────────────────────────────────────────────────────────────────────────────
// CONSTANTS
// ─────────────────────────────────────────────────────────────────────────────

/// TTL extensions for persistent storage entries (in ledgers).
const LEDGER_TTL_THRESHOLD: u32 = 100_000;
const LEDGER_TTL_EXTEND_TO: u32 = 500_000;

// ─────────────────────────────────────────────────────────────────────────────
// STORAGE KEYS
// ─────────────────────────────────────────────────────────────────────────────

#[contracttype]
pub enum DataKey {
    /// Contract administrator address.
    Admin,
    /// Contract configuration (token + treasury).
    Config,
    /// Ordered list of vouchers held by an account: Vec<Voucher>.
    Vouchers(Address),
}

// ─────────────────────────────────────────────────────────────────────────────
// TYPES
// ─────────────────────────────────────────────────────────────────────────────

/// A single voucher batch issued to a holder.
///
/// Vouchers within a holder's list are always kept in ascending `issued_at`
/// order so that the oldest-first redemption algorithm is a simple front-to-
/// back scan with no sorting required.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Voucher {
    /// Face value of this voucher (in the smallest token unit).
    pub amount: i128,
    /// Ledger timestamp (seconds) when this voucher was issued.
    pub issued_at: u64,
    /// Ledger timestamp (seconds) after which this voucher is expired and
    /// can no longer be redeemed.
    pub expires_at: u64,
}

/// Immutable contract configuration set at initialisation.
#[contracttype]
#[derive(Clone, Debug)]
pub struct Config {
    /// SEP-41 token used for all value transfers.
    pub token: Address,
    /// Treasury address that receives swept (expired) voucher value.
    pub treasury: Address,
}

/// Return value of `redeem` — describes what actually happened.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RedeemResult {
    /// Total value successfully transferred to the caller.
    pub redeemed: i128,
    /// Number of voucher entries (fully or partially) consumed.
    pub vouchers_consumed: u32,
}

/// Return value of `sweep` — describes what was moved to the treasury.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SweepResult {
    /// Total value moved to the treasury.
    pub swept: i128,
    /// Number of expired voucher entries removed.
    pub vouchers_removed: u32,
}

// ─────────────────────────────────────────────────────────────────────────────
// CONTRACT
// ─────────────────────────────────────────────────────────────────────────────

#[contract]
pub struct VouchersContract;

#[contractimpl]
impl VouchersContract {
    // ───────────── INITIALISATION ─────────────

    /// Set up the contract.  Can only be called once.
    ///
    /// * `admin`    – address that may issue and revoke vouchers
    /// * `token`    – SEP-41 token contract used for all transfers
    /// * `treasury` – destination for swept expired-voucher value
    pub fn initialize(env: Env, admin: Address, token: Address, treasury: Address) {
        admin.require_auth();

        if env.storage().instance().has(&DataKey::Admin) {
            panic!("already initialized");
        }

        env.storage().instance().set(&DataKey::Admin, &admin);
        env.storage()
            .instance()
            .set(&DataKey::Config, &Config { token, treasury });

        env.events().publish(
            (symbol_short!("init"), admin.clone()),
            admin,
        );
    }

    // ───────────── VOUCHER ISSUANCE ─────────────

    /// Issue a voucher to `recipient`.
    ///
    /// The admin transfers `amount` tokens from their own account into the
    /// contract's escrow, then records the voucher for `recipient`.
    ///
    /// * `recipient`  – account that will be able to redeem this voucher
    /// * `amount`     – face value (must be > 0)
    /// * `expires_at` – Unix timestamp after which the voucher expires
    pub fn issue(env: Env, admin: Address, recipient: Address, amount: i128, expires_at: u64) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);

        if amount <= 0 {
            panic!("amount must be positive");
        }

        let now = env.ledger().timestamp();
        if expires_at <= now {
            panic!("expires_at must be in the future");
        }

        // Pull tokens from admin into escrow.
        let config = Self::config(&env);
        token::Client::new(&env, &config.token).transfer(
            &admin,
            &env.current_contract_address(),
            &amount,
        );

        // Append voucher to recipient's list (list stays in issued_at order
        // because we always append and issue time only moves forward).
        let mut vouchers = Self::vouchers(&env, &recipient);
        vouchers.push_back(Voucher {
            amount,
            issued_at: now,
            expires_at,
        });
        Self::save_vouchers(&env, &recipient, &vouchers);

        env.events().publish(
            (symbol_short!("issued"), recipient.clone()),
            (amount, expires_at),
        );
    }

    // ───────────── REDEMPTION ─────────────

    /// Redeem vouchers for in-game value.
    ///
    /// Consumes the **oldest unexpired** vouchers first until `amount` is
    /// satisfied or no more unexpired vouchers remain.  Expired vouchers are
    /// skipped (never consumed) and remain in the holder's list for the next
    /// `sweep` call.
    ///
    /// Panics if the total unexpired balance is less than `amount`.
    ///
    /// Returns a [`RedeemResult`] describing what was transferred.
    pub fn redeem(env: Env, holder: Address, amount: i128) -> RedeemResult {
        holder.require_auth();

        if amount <= 0 {
            panic!("amount must be positive");
        }

        let now = env.ledger().timestamp();
        let vouchers = Self::vouchers(&env, &holder);

        // ── Pass 1: verify sufficient unexpired balance ──────────────────────
        let mut available: i128 = 0;
        for v in vouchers.iter() {
            if v.expires_at > now {
                available = available.checked_add(v.amount).expect("overflow");
            }
        }
        if available < amount {
            panic!("insufficient unexpired balance");
        }

        // ── Pass 2: consume oldest-first until satisfied ─────────────────────
        let mut remaining = amount;
        let mut new_vouchers: Vec<Voucher> = Vec::new(&env);
        let mut vouchers_consumed: u32 = 0;

        for v in vouchers.iter() {
            if remaining == 0 {
                // Redemption already satisfied — keep the rest as-is.
                new_vouchers.push_back(v);
                continue;
            }

            if v.expires_at <= now {
                // Expired — skip for redemption, retain for sweep.
                new_vouchers.push_back(v);
                continue;
            }

            // Unexpired voucher: consume as much as needed.
            if v.amount <= remaining {
                // Fully consumed.
                remaining -= v.amount;
                vouchers_consumed += 1;
                // Drop this voucher (don't push to new_vouchers).
            } else {
                // Partially consumed — keep the leftover.
                new_vouchers.push_back(Voucher {
                    amount: v.amount - remaining,
                    issued_at: v.issued_at,
                    expires_at: v.expires_at,
                });
                remaining = 0;
                vouchers_consumed += 1;
            }
        }

        // Persist the updated voucher list.
        Self::save_vouchers(&env, &holder, &new_vouchers);

        // Transfer redeemed value to holder.
        let config = Self::config(&env);
        token::Client::new(&env, &config.token).transfer(
            &env.current_contract_address(),
            &holder,
            &amount,
        );

        env.events().publish(
            (symbol_short!("redeemed"), holder),
            (amount, vouchers_consumed),
        );

        RedeemResult {
            redeemed: amount,
            vouchers_consumed,
        }
    }

    // ───────────── EXPIRY SWEEP ─────────────

    /// Permissionless sweep: anyone may call this to remove all expired
    /// vouchers from `holder`'s list and send their combined value to the
    /// treasury.
    ///
    /// Returns a [`SweepResult`] describing what was moved.
    pub fn sweep(env: Env, holder: Address) -> SweepResult {
        let now = env.ledger().timestamp();
        let vouchers = Self::vouchers(&env, &holder);

        let mut swept: i128 = 0;
        let mut vouchers_removed: u32 = 0;
        let mut live_vouchers: Vec<Voucher> = Vec::new(&env);

        for v in vouchers.iter() {
            if v.expires_at <= now {
                swept = swept.checked_add(v.amount).expect("overflow");
                vouchers_removed += 1;
            } else {
                live_vouchers.push_back(v);
            }
        }

        if swept == 0 {
            // Nothing to do — return early without any writes.
            return SweepResult {
                swept: 0,
                vouchers_removed: 0,
            };
        }

        // Persist the pruned voucher list.
        Self::save_vouchers(&env, &holder, &live_vouchers);

        // Transfer expired value to treasury.
        let config = Self::config(&env);
        token::Client::new(&env, &config.token).transfer(
            &env.current_contract_address(),
            &config.treasury,
            &swept,
        );

        env.events().publish(
            (symbol_short!("swept"), holder),
            (swept, vouchers_removed),
        );

        SweepResult {
            swept,
            vouchers_removed,
        }
    }

    // ───────────── READ-ONLY QUERIES ─────────────

    /// Total unexpired balance held by `holder` at the current ledger time.
    pub fn balance(env: Env, holder: Address) -> i128 {
        let now = env.ledger().timestamp();
        let mut total: i128 = 0;
        for v in Self::vouchers(&env, &holder).iter() {
            if v.expires_at > now {
                total = total.checked_add(v.amount).expect("overflow");
            }
        }
        total
    }

    /// Total expired-but-not-yet-swept balance held by `holder`.
    pub fn expired_balance(env: Env, holder: Address) -> i128 {
        let now = env.ledger().timestamp();
        let mut total: i128 = 0;
        for v in Self::vouchers(&env, &holder).iter() {
            if v.expires_at <= now {
                total = total.checked_add(v.amount).expect("overflow");
            }
        }
        total
    }

    /// Return the full voucher list for `holder` (live + expired).
    pub fn get_vouchers(env: Env, holder: Address) -> Vec<Voucher> {
        Self::vouchers(&env, &holder)
    }

    /// Return the current admin address.
    pub fn get_admin(env: Env) -> Address {
        env.storage()
            .instance()
            .get(&DataKey::Admin)
            .expect("not initialized")
    }

    /// Return the current contract configuration.
    pub fn get_config(env: Env) -> Config {
        Self::config(&env)
    }

    // ───────────── ADMIN OPERATIONS ─────────────

    /// Transfer the admin role to a new address.
    pub fn transfer_admin(env: Env, admin: Address, new_admin: Address) {
        admin.require_auth();
        Self::assert_admin(&env, &admin);
        env.storage().instance().set(&DataKey::Admin, &new_admin);

        env.events().publish(
            (symbol_short!("adm_xfer"), admin),
            new_admin,
        );
    }

    // ───────────── INTERNAL HELPERS ─────────────

    fn assert_admin(env: &Env, caller: &Address) {
        let admin: Address = env
            .storage()
            .instance()
            .get(&DataKey::Admin)
            .expect("not initialized");
        if admin != *caller {
            panic!("admin only");
        }
    }

    fn config(env: &Env) -> Config {
        env.storage()
            .instance()
            .get(&DataKey::Config)
            .expect("not initialized")
    }

    fn vouchers(env: &Env, holder: &Address) -> Vec<Voucher> {
        env.storage()
            .persistent()
            .get(&DataKey::Vouchers(holder.clone()))
            .unwrap_or(Vec::new(env))
    }

    fn save_vouchers(env: &Env, holder: &Address, vouchers: &Vec<Voucher>) {
        let key = DataKey::Vouchers(holder.clone());
        env.storage().persistent().set(&key, vouchers);
        env.storage()
            .persistent()
            .extend_ttl(&key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND_TO);
    }
}
