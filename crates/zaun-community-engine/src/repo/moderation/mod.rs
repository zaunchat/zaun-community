//! Moderation rows (specification §8.10, `schema.md`): lockdowns, reports and their evidence.

pub(crate) mod codec;
pub(crate) mod evidence;
pub(crate) mod lockdown_expiry;
pub(crate) mod lockdowns;
pub(crate) mod report_status;
pub(crate) mod report_text;
pub(crate) mod reports;
