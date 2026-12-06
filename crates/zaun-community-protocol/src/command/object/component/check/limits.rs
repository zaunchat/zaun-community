//! The limits of a message's or modal's components (§8.14).

use super::walk::{Place, Walk};
use crate::command::object::component::Component;
use crate::command::{BodyError, check};
use crate::ids::AttachmentId;
use crate::limits::{COMPONENT_ROWS, MODAL_ITEMS, MODAL_TITLE};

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
    super::fields::custom_id(custom_id)?;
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
