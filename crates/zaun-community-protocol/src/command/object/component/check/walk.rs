//! The walk over a component tree and where each component may appear (§8.14).

use std::collections::BTreeSet;

use crate::command::object::component::Component;
use crate::command::{BodyError, check};
use crate::limits::{COMPONENT_ROW_BUTTONS, COMPONENTS_TOTAL, SECTION_TEXTS, TEXT_DISPLAY_TOTAL};

/// Where a component sits; decides which kinds may appear there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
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
pub(super) struct Walk<'a> {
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
        if let Some(id) = super::fields::id(c)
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
        self.text += super::fields::check(c, place.in_modal())?;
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

    pub(super) fn all(&mut self, list: &'a [Component], place: Place) -> Result<(), BodyError> {
        list.iter().try_for_each(|c| self.visit(c, place))
    }
}
