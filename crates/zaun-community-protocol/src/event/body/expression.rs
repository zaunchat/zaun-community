//! `expression.created`, `expression.updated` and `expression.deleted` (§8.16, §9.2): the
//! catalogue's changes, on every admitted member's stream, each with the revision the
//! catalogue has after it.

use crate::prelude::*;

use crate::command::object::{Expression, ExpressionKind};
use crate::ids::ExpressionId;

/// `expression.created` and `expression.updated`: `{expression, rev}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpressionChanged {
    /// The expression as it is now.
    pub expression: Expression,
    /// The catalogue's revision after the change.
    pub rev: String,
}

/// `expression.deleted`: `{expression_id, kind, rev}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpressionDeleted {
    /// The expression that is gone.
    pub expression_id: ExpressionId,
    /// What it was.
    pub kind: ExpressionKind,
    /// The catalogue's revision after the change.
    pub rev: String,
}
