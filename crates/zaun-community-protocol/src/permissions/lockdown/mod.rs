//! Emergency lockdown restrictions (specification §8.10, permissions §3.3 step 7c).

mod restrictions;
mod row;

pub use restrictions::LockdownRestrictions;
pub use row::{EXPENSIVE_EXEMPT, EXPENSIVE_HISTORY_DEPTH, EXPENSIVE_MEMBER_PAGE, Lockdown};
