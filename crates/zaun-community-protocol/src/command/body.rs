//! The traits every command body implements.

use super::BodyError;

/// State-free checks of one body.
pub trait Validate {
    /// Checks §12 limits, ranges and spec rules that need no community state.
    ///
    /// # Errors
    /// The first violated rule.
    fn validate(&self) -> Result<(), BodyError>;
}

/// Something done with a command body of a type known only at run time
/// ([`Command::visit`](super::Command::visit)).
pub trait BodyVisitor {
    /// The result.
    type Output;
    /// Called with the typed body.
    fn visit<B: Body>(self, body: &B) -> Self::Output;
}

/// A command body type: its wire name and response body type.
pub trait Body: Validate + serde::Serialize + serde::de::DeserializeOwned {
    /// The command's `type`.
    const NAME: &'static str;
    /// The `ok: true` response body.
    type Response;
}
