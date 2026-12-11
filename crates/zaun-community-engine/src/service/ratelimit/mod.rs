//! Rate limiting (governance.md §10, specification §11, §12): token buckets, the layered
//! limiter, what a command costs and weighs, standing, repeat offenders, duplicates, raids,
//! load shedding, persisted quotas and the default rules.

pub(crate) mod abuse;
pub(crate) mod alert;
pub(crate) mod bill;
pub(crate) mod bucket;
pub(crate) mod dupes;
pub(crate) mod limiter;
pub(crate) mod load;
pub(crate) mod offenders;
pub(crate) mod plan;
pub(crate) mod quota;
pub(crate) mod raid;
pub(crate) mod rules;
pub(crate) mod standing;
pub(crate) mod stats;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_spam;
pub(crate) mod trust;
pub(crate) mod weigh;
pub(crate) mod who;
