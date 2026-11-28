//! `reports` text columns (`schema.md`): the category, status and outcome wire names.

use zaun_community_protocol::command::object::{Outcome, ReportCategory, ReportStatus};

/// `reports.category`.
pub(super) const fn category(c: ReportCategory) -> &'static str {
    match c {
        ReportCategory::Spam => "spam",
        ReportCategory::Harassment => "harassment",
        ReportCategory::Illegal => "illegal",
        ReportCategory::Exploitation => "exploitation",
        ReportCategory::Rules => "rules",
        ReportCategory::Other => "other",
    }
}

/// Parses [`category`] text.
pub(super) fn parse_category(s: &str) -> Option<ReportCategory> {
    Some(match s {
        "spam" => ReportCategory::Spam,
        "harassment" => ReportCategory::Harassment,
        "illegal" => ReportCategory::Illegal,
        "exploitation" => ReportCategory::Exploitation,
        "rules" => ReportCategory::Rules,
        "other" => ReportCategory::Other,
        _ => return None,
    })
}

/// `reports.status`.
pub(super) const fn status(s: ReportStatus) -> &'static str {
    match s {
        ReportStatus::Open => "open",
        ReportStatus::Reviewing => "reviewing",
        ReportStatus::Resolved => "resolved",
    }
}

/// Parses [`status`] text.
pub(super) fn parse_status(s: &str) -> Option<ReportStatus> {
    Some(match s {
        "open" => ReportStatus::Open,
        "reviewing" => ReportStatus::Reviewing,
        "resolved" => ReportStatus::Resolved,
        _ => return None,
    })
}

/// `reports.outcome`.
pub(super) const fn outcome(o: Outcome) -> &'static str {
    match o {
        Outcome::ActionTaken => "action_taken",
        Outcome::NoAction => "no_action",
        Outcome::Duplicate => "duplicate",
        Outcome::Invalid => "invalid",
    }
}

/// Parses [`outcome`] text.
pub(super) fn parse_outcome(s: &str) -> Option<Outcome> {
    Some(match s {
        "action_taken" => Outcome::ActionTaken,
        "no_action" => Outcome::NoAction,
        "duplicate" => Outcome::Duplicate,
        "invalid" => Outcome::Invalid,
        _ => return None,
    })
}
