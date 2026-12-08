//! The AutoMod rule object (specification §8.17): what the host checks members' messages,
//! names and statuses against, and what it does on a match.

use crate::prelude::*;

use crate::ids::AutomodRuleId;
use crate::limits::{
    AUTOMOD_ALLOW_MAX, AUTOMOD_BLOCK_MESSAGE_MAX, AUTOMOD_DOMAIN, AUTOMOD_DOMAINS_MAX,
    AUTOMOD_EXEMPT_CHANNELS_MAX, AUTOMOD_EXEMPT_ROLES_MAX, AUTOMOD_KEYWORD, AUTOMOD_KEYWORDS_MAX,
    AUTOMOD_MENTIONS, AUTOMOD_REGEX, AUTOMOD_REGEX_MAX, AUTOMOD_RULE_NAME, AUTOMOD_TIMEOUT_S,
};

/// An AutoMod rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomodRule {
    /// Host-assigned id.
    pub rule_id: AutomodRuleId,
    /// 1–100 scalars.
    pub name: String,
    /// A disabled rule is kept but never checked.
    pub enabled: bool,
    /// What it looks for.
    pub trigger: AutomodTrigger,
    /// What the host does on a match: 1–3, each kind at most once.
    pub actions: Vec<AutomodAction>,
    /// Members holding any of these roles are not checked.
    pub exempt_roles: Vec<RoleId>,
    /// Messages in these channels, or in channels of these categories, are not checked.
    pub exempt_channels: Vec<ChannelId>,
    /// The member who created it.
    pub creator_id: MemberId,
    /// Creation time, ms.
    pub created_at: u64,
    /// Last change, ms.
    pub updated_at: u64,
}

/// What a rule looks for (`{t, …}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum AutomodTrigger {
    /// Words in a message's text: `keywords` with Discord's wildcards, `regex` patterns,
    /// and an `allow` list that excuses a match.
    Keyword {
        /// `word` (the whole word), `word*` (a word starting with it), `*word` (ending with
        /// it), `*word*` (anywhere). Several words are a phrase.
        #[serde(default)]
        keywords: Vec<String>,
        /// Regular expressions (the host's linear-time dialect: no look-around, no
        /// backreferences).
        #[serde(default)]
        regex: Vec<String>,
        /// Words a match may be part of without triggering, with the same wildcards.
        #[serde(default)]
        allow: Vec<String>,
    },
    /// More than `max_mentions` unique members and roles mentioned in one message
    /// (`@everyone` counts as one).
    MentionSpam {
        /// 1–50.
        max_mentions: u32,
    },
    /// Links in a message: every link when `domains` is empty, else links to these domains
    /// and their subdomains; never those to an `allow` domain.
    Links {
        /// Lower-case domain names.
        #[serde(default)]
        domains: Vec<String>,
        /// Lower-case domain names whose links never trigger.
        #[serde(default)]
        allow: Vec<String>,
    },
    /// A member's display name or custom status text: at join, `member.update` and
    /// `member.status.set`. The fields are those of `keyword`.
    MemberProfile {
        /// As `keyword`'s.
        #[serde(default)]
        keywords: Vec<String>,
        /// As `keyword`'s.
        #[serde(default)]
        regex: Vec<String>,
        /// As `keyword`'s.
        #[serde(default)]
        allow: Vec<String>,
    },
}

/// The kind of a trigger, without its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomodTriggerKind {
    /// [`AutomodTrigger::Keyword`].
    Keyword,
    /// [`AutomodTrigger::MentionSpam`].
    MentionSpam,
    /// [`AutomodTrigger::Links`].
    Links,
    /// [`AutomodTrigger::MemberProfile`].
    MemberProfile,
}

impl AutomodTrigger {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> AutomodTriggerKind {
        match self {
            Self::Keyword { .. } => AutomodTriggerKind::Keyword,
            Self::MentionSpam { .. } => AutomodTriggerKind::MentionSpam,
            Self::Links { .. } => AutomodTriggerKind::Links,
            Self::MemberProfile { .. } => AutomodTriggerKind::MemberProfile,
        }
    }

    /// The state-free checks: counts, lengths, wildcard placement and domain syntax. The
    /// host also compiles each `regex` and refuses one too large for its limits.
    ///
    /// # Errors
    /// `trigger.<field>` at fault.
    pub fn validate(&self) -> Result<(), BodyError> {
        match self {
            Self::Keyword {
                keywords,
                regex,
                allow,
            }
            | Self::MemberProfile {
                keywords,
                regex,
                allow,
            } => {
                words("trigger.keywords", keywords, AUTOMOD_KEYWORDS_MAX)?;
                words("trigger.allow", allow, AUTOMOD_ALLOW_MAX)?;
                check::count("trigger.regex", regex.len(), AUTOMOD_REGEX_MAX)?;
                for r in regex {
                    check::text("trigger.regex", r, AUTOMOD_REGEX)?;
                }
                if keywords.is_empty() && regex.is_empty() {
                    return Err(BodyError::bad(
                        "trigger.keywords",
                        "needs a keyword or regex",
                    ));
                }
                Ok(())
            }
            Self::MentionSpam { max_mentions } => check::range(
                "trigger.max_mentions",
                *max_mentions,
                AUTOMOD_MENTIONS.0,
                AUTOMOD_MENTIONS.1,
            ),
            Self::Links { domains, allow } => {
                for (field, list) in [("trigger.domains", domains), ("trigger.allow", allow)] {
                    check::count(field, list.len(), AUTOMOD_DOMAINS_MAX)?;
                    if !list.iter().all(|d| domain_ok(d)) {
                        return Err(BodyError::bad(field, "not a lower-case domain name"));
                    }
                }
                Ok(())
            }
        }
    }
}

/// Keywords or allow-list entries: at most `max`, each 1–60 scalars with `*` only at its
/// ends, something besides the wildcards, and no white space at either end.
fn words(field: &str, list: &[String], max: usize) -> Result<(), BodyError> {
    check::count(field, list.len(), max)?;
    for w in list {
        check::text(field, w, AUTOMOD_KEYWORD)?;
        let core = w.strip_prefix('*').unwrap_or(w);
        let core = core.strip_suffix('*').unwrap_or(core);
        if core.is_empty() || core.contains('*') {
            return Err(BodyError::bad(field, "`*` only at either end of a word"));
        }
        if core.trim() != core {
            return Err(BodyError::bad(field, "white space at an end"));
        }
    }
    Ok(())
}

/// A lower-case DNS name: labels of `a-z`, `0-9` and `-`, separated by dots.
#[must_use]
pub fn domain_ok(d: &str) -> bool {
    (AUTOMOD_DOMAIN.0..=AUTOMOD_DOMAIN.1).contains(&d.len())
        && d.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// What the host does when a rule matches (`{t, …}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum AutomodAction {
    /// Refuses the message (`BLOCKED{reason: message}`) or the name or status change. At
    /// join a matching name is replaced instead.
    Block {
        /// What the member is told, ≤ 150 scalars; absent: a generic text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// Posts `automod.alert` in this channel.
    Alert {
        /// A text channel of the community.
        channel_id: ChannelId,
    },
    /// Times the member out.
    Timeout {
        /// 1 s – 28 days.
        duration_s: u64,
    },
}

impl AutomodAction {
    /// The action's `t`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Block { .. } => "block",
            Self::Alert { .. } => "alert",
            Self::Timeout { .. } => "timeout",
        }
    }
}

/// A rule's actions: 1–3, each kind at most once, each within its limits.
///
/// # Errors
/// `actions` at fault.
pub fn check_actions(actions: &[AutomodAction]) -> Result<(), BodyError> {
    if actions.is_empty() {
        return Err(BodyError::bad("actions", "needs an action"));
    }
    check::count("actions", actions.len(), 3)?;
    check::unique(
        "actions",
        actions
            .iter()
            .map(AutomodAction::kind)
            .collect::<Vec<_>>()
            .iter(),
    )?;
    for a in actions {
        match a {
            AutomodAction::Block { message } => check::opt_text(
                "actions.message",
                message.as_deref(),
                (1, AUTOMOD_BLOCK_MESSAGE_MAX),
            )?,
            AutomodAction::Alert { .. } => {}
            AutomodAction::Timeout { duration_s } => check::range(
                "actions.duration_s",
                *duration_s,
                AUTOMOD_TIMEOUT_S.0,
                AUTOMOD_TIMEOUT_S.1,
            )?,
        }
    }
    Ok(())
}

/// A rule's name: 1–100 scalars.
///
/// # Errors
/// `name`.
pub fn check_name(name: &str) -> Result<(), BodyError> {
    check::text("name", name, AUTOMOD_RULE_NAME)
}

/// Exempt roles (not `@everyone`) and channels: within their counts, none twice.
///
/// # Errors
/// `exempt_roles` or `exempt_channels`.
pub fn check_exempt_roles(roles: &[RoleId]) -> Result<(), BodyError> {
    check::count("exempt_roles", roles.len(), AUTOMOD_EXEMPT_ROLES_MAX)?;
    check::unique("exempt_roles", roles)?;
    check::not_everyone("exempt_roles", roles)
}

/// Exempt channels: within their count, none twice.
///
/// # Errors
/// `exempt_channels`.
pub fn check_exempt_channels(channels: &[ChannelId]) -> Result<(), BodyError> {
    check::count(
        "exempt_channels",
        channels.len(),
        AUTOMOD_EXEMPT_CHANNELS_MAX,
    )?;
    check::unique("exempt_channels", channels)
}

/// What an alert or audit entry says was checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomodSource {
    /// `message.send`.
    Message,
    /// `message.edit`.
    Edit,
    /// The display name at `member.update`.
    DisplayName,
    /// The custom status text at `member.status.set`.
    Status,
    /// The display name a member joined with.
    Join,
}

impl AutomodSource {
    /// The wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Edit => "edit",
            Self::DisplayName => "display_name",
            Self::Status => "status",
            Self::Join => "join",
        }
    }
}
