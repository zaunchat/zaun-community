//! What the abuse defences do beyond plain budgets (specification §12 "Rate limits"): how
//! standing scales a member's own buckets, when a repeated message is refused, when ignored
//! `retry_after_ms` hints turn into a cooldown, what counts as a raid and when load is shed.
//! Configuration, not protocol: `[limits]` in `zaun-host.toml` sets it.

const MINUTE: u64 = 60_000;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

/// The abuse settings in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbuseConfig {
    /// A new member's share of its own content budgets, percent.
    pub new_pct: u16,
    /// A new member's share while its community is under a raid, percent.
    pub raid_new_pct: u16,
    /// A trusted member's (a member of `trusted_after_ms`, a moderator or a bot) share,
    /// percent.
    pub trusted_pct: u16,
    /// The owner's share, percent; the owner never cools down nor is shed.
    pub owner_pct: u16,
    /// A member is new this long after it joined, unless it holds a role.
    pub new_member_ms: u64,
    /// A member is trusted this long after it joined.
    pub trusted_after_ms: u64,
    /// Copies of one message (as normalised) accepted per `duplicate_window_ms`; 0 = off.
    pub duplicates: u8,
    /// The duplicate window.
    pub duplicate_window_ms: u64,
    /// Messages of one shape (digits and short words varying, `dupes.rs`) accepted per
    /// `duplicate_window_ms`; 0 = off.
    pub near_duplicates: u8,
    /// Kept uploads one member may have in progress at once, at standing 100 % (scaled like
    /// the content budgets, at least one); 0 = off.
    pub uploads: u8,
    /// A bot's share of its own budgets when the owner lets it post faster (its role holds
    /// `BYPASS_SLOWMODE` or `ADMINISTRATOR`), percent; also its share of its member budgets.
    pub bot_boost_pct: u16,
    /// All bots together: their share of each host-wide budget, percent (`bots.*` rules).
    pub bots_host_pct: u16,
    /// Ignored hints (a request well before its `retry_after_ms`) before a cooldown; 0 = off.
    pub strikes: u8,
    /// The first cooldown; each next one is four times longer.
    pub cooldown_ms: u64,
    /// The longest cooldown.
    pub cooldown_max_ms: u64,
    /// Admissions per `raid_window_ms` that make a raid (and five times the usual rate).
    pub raid_joins: u32,
    /// The raid window.
    pub raid_window_ms: u64,
    /// How long new members stay slowed after the last raid window.
    pub raid_ms: u64,
    /// Host load (per mille) past which typing and presence signals are dropped.
    pub shed_signals: u32,
    /// Host load (per mille) past which bulk reads from non-moderators are refused.
    pub shed_bulk: u32,
}

impl Default for AbuseConfig {
    fn default() -> Self {
        Self {
            new_pct: 50,
            raid_new_pct: 25,
            trusted_pct: 200,
            owner_pct: 400,
            new_member_ms: DAY,
            trusted_after_ms: 30 * DAY,
            duplicates: 4,
            duplicate_window_ms: MINUTE,
            near_duplicates: 8,
            uploads: 4,
            bot_boost_pct: 400,
            bots_host_pct: 25,
            strikes: 10,
            cooldown_ms: 15_000,
            cooldown_max_ms: 15 * MINUTE,
            raid_joins: 30,
            raid_window_ms: 10 * MINUTE,
            raid_ms: 30 * MINUTE,
            shed_signals: 500,
            shed_bulk: 750,
        }
    }
}

/// A named starting point for `[limits]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// A small machine: the host-wide aggregates at a quarter.
    Small,
    /// The defaults.
    Default,
    /// A big host with big communities: community, channel and host aggregates ×4.
    Large,
    /// Tighter per-member budgets and quicker abuse responses.
    Strict,
}

impl Preset {
    /// The preset named `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "small" => Some(Self::Small),
            "default" => Some(Self::Default),
            "large" => Some(Self::Large),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }

    /// The scale (percent) of the default rule of `scope` under this preset.
    #[must_use]
    pub fn scale(self, scope: &str) -> u16 {
        match (self, scope) {
            (Self::Small, "host") => 25,
            (Self::Large, "channel" | "community" | "probation" | "host" | "bots") => 400,
            (Self::Strict, "connection" | "member" | "member_bytes" | "bot" | "bot_edits") => 50,
            _ => 100,
        }
    }

    /// The abuse settings of this preset.
    #[must_use]
    pub fn abuse(self) -> AbuseConfig {
        let d = AbuseConfig::default();
        match self {
            Self::Small | Self::Default => d,
            Self::Large => AbuseConfig {
                raid_joins: 120,
                uploads: 6,
                ..d
            },
            Self::Strict => AbuseConfig {
                new_pct: 25,
                raid_new_pct: 10,
                duplicates: 2,
                near_duplicates: 5,
                uploads: 2,
                bots_host_pct: 15,
                strikes: 5,
                cooldown_ms: 30_000,
                raid_joins: 15,
                ..d
            },
        }
    }
}
