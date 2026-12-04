//! Where each component may appear, and the limits of a message's or modal's components
//! (§8.14).

mod fields;

use std::collections::BTreeSet;

use super::Component;
use crate::command::{BodyError, check};
use crate::ids::AttachmentId;
use crate::limits::{
    COMPONENT_ROW_BUTTONS, COMPONENT_ROWS, COMPONENTS_TOTAL, MODAL_ITEMS, MODAL_TITLE,
    SECTION_TEXTS, TEXT_DISPLAY_TOTAL,
};

/// Where a component sits; decides which kinds may appear there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Top { v2: bool },
    Row,
    Container,
    SectionText,
    Accessory,
    ModalTop,
    LabelInput,
}

impl Place {
    const fn allows(self, kind: u8) -> bool {
        match self {
            Self::Top { v2: false } => kind == 1,
            Self::Top { v2: true } => matches!(kind, 1 | 9 | 10 | 12 | 13 | 14 | 17),
            Self::Row => matches!(kind, 2 | 3 | 5..=8),
            Self::Container => matches!(kind, 1 | 9 | 10 | 12 | 13 | 14),
            Self::SectionText => kind == 10,
            Self::Accessory => matches!(kind, 2 | 11),
            Self::ModalTop => matches!(kind, 10 | 18),
            Self::LabelInput => matches!(kind, 3..=8 | 19 | 21..=23),
        }
    }

    const fn in_modal(self) -> bool {
        matches!(self, Self::ModalTop | Self::LabelInput)
    }
}

/// The running totals of one message or modal.
#[derive(Default)]
struct Walk<'a> {
    total: usize,
    text: usize,
    custom_ids: BTreeSet<&'a str>,
    ids: BTreeSet<u32>,
}

impl<'a> Walk<'a> {
    fn visit(&mut self, c: &'a Component, place: Place) -> Result<(), BodyError> {
        if !place.allows(c.kind()) {
            return Err(BodyError::bad(
                "components.type",
                format!("type {} is not allowed here", c.kind()),
            ));
        }
        self.total += 1;
        check::count("components", self.total, COMPONENTS_TOTAL)?;
        if let Some(id) = fields::id(c)
            && !self.ids.insert(id)
        {
            return Err(BodyError::bad("components.id", "contains a duplicate"));
        }
        if let Some(custom_id) = c.custom_id()
            && !self.custom_ids.insert(custom_id)
        {
            return Err(BodyError::bad(
                "components.custom_id",
                "contains a duplicate",
            ));
        }
        self.text += fields::check(c, place.in_modal())?;
        if self.text > TEXT_DISPLAY_TOTAL {
            return Err(BodyError::too_large(
                "components.content",
                TEXT_DISPLAY_TOTAL,
            ));
        }
        self.children(c)
    }

    fn children(&mut self, c: &'a Component) -> Result<(), BodyError> {
        match c {
            Component::ActionRow(row) => {
                let buttons = row.components.iter().filter(|c| c.kind() == 2).count();
                let ok = match row.components.len() {
                    1 => true,
                    n => buttons == n && n <= COMPONENT_ROW_BUTTONS,
                };
                if !ok || row.components.is_empty() {
                    return Err(BodyError::bad(
                        "components.components",
                        "an action row holds 1–5 buttons or one select",
                    ));
                }
                self.all(&row.components, Place::Row)
            }
            Component::Container(box_) => self.all(&box_.components, Place::Container),
            Component::Section(section) => {
                let (min, max) = SECTION_TEXTS;
                if !(min..=max).contains(&section.components.len()) {
                    return Err(BodyError::bad(
                        "components.components",
                        "a section holds 1–3 texts",
                    ));
                }
                self.all(&section.components, Place::SectionText)?;
                self.visit(&section.accessory, Place::Accessory)
            }
            Component::Label(label) => self.visit(&label.component, Place::LabelInput),
            _ => Ok(()),
        }
    }

    fn all(&mut self, list: &'a [Component], place: Place) -> Result<(), BodyError> {
        list.iter().try_for_each(|c| self.visit(c, place))
    }
}

/// A message's components: at most five action rows without `IS_COMPONENTS_V2`, the V2
/// layout kinds with it; at most 40 in all, unique `id`s and `custom_id`s.
///
/// # Errors
/// `BAD_REQUEST` naming the field, or `PAYLOAD_TOO_LARGE` for a count or text over its limit.
pub fn check_message_components(components: &[Component], v2: bool) -> Result<(), BodyError> {
    if !v2 {
        check::count("components", components.len(), COMPONENT_ROWS)?;
    }
    Walk::default().all(components, Place::Top { v2 })
}

/// A modal (`MODAL` response): `custom_id`, `title` 1–45 and 1–5 labels or text displays.
///
/// # Errors
/// As [`check_message_components`].
pub fn check_modal(
    custom_id: &str,
    title: &str,
    components: &[Component],
) -> Result<(), BodyError> {
    fields::custom_id(custom_id)?;
    check::text("title", title, MODAL_TITLE)?;
    let (min, max) = MODAL_ITEMS;
    check::count("components", components.len(), max)?;
    if components.len() < min {
        return Err(BodyError::bad("components", "a modal needs a field"));
    }
    Walk::default().all(components, Place::ModalTop)
}

/// Every attachment the components show (thumbnails, gallery pictures, files), with the
/// field naming it; each must be an attachment of the same message.
#[must_use]
pub fn component_attachments(components: &[Component]) -> Vec<(&'static str, AttachmentId)> {
    let mut out = Vec::new();
    let mut stack: Vec<&Component> = components.iter().collect();
    while let Some(c) = stack.pop() {
        match c {
            Component::Thumbnail(t) => out.push(("components.media", t.media)),
            Component::MediaGallery(g) => {
                out.extend(g.items.iter().map(|i| ("components.items.media", i.media)));
            }
            Component::File(f) => out.push(("components.file", f.file)),
            _ => stack.extend(c.children()),
        }
    }
    out
}
