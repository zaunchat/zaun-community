//! State-free checks shared by the message commands.

use crate::command::{BodyError, check};
use crate::limits::MESSAGE_CONTENT;

/// Content may be empty only beside an attachment or an embed (§8.5).
pub(super) fn content(value: &str, has_more: bool) -> Result<(), BodyError> {
    let (min, max) = MESSAGE_CONTENT;
    check::text("content", value, (if has_more { 0 } else { min }, max))
}
