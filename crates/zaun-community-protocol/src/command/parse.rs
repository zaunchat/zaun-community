//! [`Command::parse`]: decoding and checking a received body.

use super::{BodyError, Command, TypeClass, classify};

impl Command {
    /// Decodes `body` (the envelope's raw `body` JSON) as the command `type_` and runs its
    /// state-free checks.
    ///
    /// # Errors
    /// - `type_` unknown or in a §13 namespace → [`BodyError::UnsupportedCommand`];
    /// - a §8.11 reserved command → [`BodyError::UnsupportedFeature`] naming it;
    /// - a malformed body → [`BodyError::BadRequest`] (with the top-level field when known);
    /// - a failed check → whatever [`Command::validate`] returns.
    pub fn parse(type_: &str, body: &str) -> Result<Self, BodyError> {
        match Self::decode(type_, body)? {
            Some(command) => command.validate().map(|()| command),
            None => Err(match classify(type_) {
                TypeClass::ReservedNamed => BodyError::unsupported(type_),
                TypeClass::Known | TypeClass::ReservedNamespace | TypeClass::Unknown => {
                    BodyError::UnsupportedCommand
                }
            }),
        }
    }
}
