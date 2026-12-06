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

/// One component (§8.14). The variant is the wire `type` number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Component {
    /// 1: a row of up to five buttons or one select.
    ActionRow(ActionRow),
    /// 2.
    Button(Button),
    /// 3.
    StringSelect(StringSelect),
    /// 4: modal only, inside a label.
    TextInput(TextInput),
    /// 5.
    UserSelect(EntitySelect),
    /// 6.
    RoleSelect(EntitySelect),
    /// 7: members and roles.
    MentionableSelect(EntitySelect),
    /// 8.
    ChannelSelect(EntitySelect),
    /// 9: text with a button or thumbnail beside it (V2).
    Section(Section),
    /// 10: markdown text (V2, modal).
    TextDisplay(TextDisplay),
    /// 11: a small picture, only as a section's accessory.
    Thumbnail(Thumbnail),
    /// 12: up to ten pictures (V2).
    MediaGallery(MediaGallery),
    /// 13: one attached file (V2).
    File(FileComponent),
    /// 14: space or a line between components (V2).
    Separator(Separator),
    /// 17: a box around other components (V2).
    Container(Container),
    /// 18: a modal field's label around one input.
    Label(Label),
    /// 19: files the invoker uploads in a modal.
    FileUpload(FileUpload),
    /// 21: one choice among options, in a modal.
    RadioGroup(RadioGroup),
    /// 22: several choices, in a modal.
    CheckboxGroup(CheckboxGroup),
    /// 23: one yes/no box, in a modal.
    Checkbox(Checkbox),
}

impl Component {
    /// The wire `type` number.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self {
            Self::ActionRow(_) => 1,
            Self::Button(_) => 2,
            Self::StringSelect(_) => 3,
            Self::TextInput(_) => 4,
            Self::UserSelect(_) => 5,
            Self::RoleSelect(_) => 6,
            Self::MentionableSelect(_) => 7,
            Self::ChannelSelect(_) => 8,
            Self::Section(_) => 9,
            Self::TextDisplay(_) => 10,
            Self::Thumbnail(_) => 11,
            Self::MediaGallery(_) => 12,
            Self::File(_) => 13,
            Self::Separator(_) => 14,
            Self::Container(_) => 17,
            Self::Label(_) => 18,
            Self::FileUpload(_) => 19,
            Self::RadioGroup(_) => 21,
            Self::CheckboxGroup(_) => 22,
            Self::Checkbox(_) => 23,
        }
    }

    /// The component's `custom_id`, for the kinds that send interactions or carry input.
    #[must_use]
    pub fn custom_id(&self) -> Option<&str> {
        match self {
            Self::Button(b) => b.custom_id.as_deref(),
            Self::StringSelect(s) => Some(&s.custom_id),
            Self::TextInput(t) => Some(&t.custom_id),
            Self::UserSelect(s)
            | Self::RoleSelect(s)
            | Self::MentionableSelect(s)
            | Self::ChannelSelect(s) => Some(&s.custom_id),
            Self::FileUpload(f) => Some(&f.custom_id),
            Self::RadioGroup(r) => Some(&r.custom_id),
            Self::CheckboxGroup(c) => Some(&c.custom_id),
            Self::Checkbox(c) => Some(&c.custom_id),
            _ => None,
        }
    }

    /// The nested components, in order (children, then a section's accessory, then a
    /// label's input).
    #[must_use]
    pub fn children(&self) -> Vec<&Self> {
        match self {
            Self::ActionRow(r) => r.components.iter().collect(),
            Self::Container(c) => c.components.iter().collect(),
            Self::Section(s) => s
                .components
                .iter()
                .chain(std::iter::once(s.accessory.as_ref()))
                .collect(),
            Self::Label(l) => vec![l.component.as_ref()],
            _ => Vec::new(),
        }
    }
}
