//! Message and modal components (specification §8.14), in Discord's shapes and numeric
//! `type` values.
//!
//! On the wire a component is a JSON object whose `type` number selects its kind, as on
//! Discord. Pictures and files name attachments of the same message, never URLs, so no
//! client fetches anything remote to show a component.

mod check;
mod find;
mod ids;
mod kinds;
mod node;
mod serde_impl;

pub use check::{check_message_components, check_modal, component_attachments};
pub use find::{find_interactive, modal_inputs};
pub use ids::assign_ids;
pub use kinds::{
    ActionRow, Button, ButtonStyle, Checkbox, CheckboxGroup, Container, DefaultValue,
    DefaultValueKind, EntitySelect, FileComponent, FileUpload, Label, MediaGallery, MediaItem,
    RadioGroup, Section, SelectOption, Separator, StringSelect, TextDisplay, TextInput,
    TextInputStyle, Thumbnail,
};
pub use node::Component;
