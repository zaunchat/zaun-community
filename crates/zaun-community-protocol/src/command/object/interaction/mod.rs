//! Interactions as delivered to bots, and their parts (specification §8.14).

mod body;
mod data;
mod kind;
mod option;
mod record;
mod resolved;

pub use body::{MessageBody, flags};
pub use data::InteractionData;
pub use kind::InteractionType;
pub use option::{OptionValue, OptionValueKind, SubmittedInput};
pub use record::{Interaction, InteractionMetadata};
pub use resolved::Resolved;
