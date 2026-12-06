//! Where each component may appear, and the limits of a message's or modal's components
//! (§8.14).

mod fields;
mod limits;
mod walk;

pub use limits::{check_message_components, check_modal, component_attachments};
