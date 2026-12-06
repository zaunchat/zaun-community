//! The field rules of each component kind (§8.14).

use crate::command::object::component::kinds::{DefaultValueKind, EntitySelect, SelectOption};
use crate::command::object::component::{ButtonStyle, Component};
use crate::command::object::embed::link;
use crate::command::{BodyError, check};
use crate::limits::{
    BUTTON_LABEL_MAX, CHECKBOX_OPTIONS, COLOR_MAX, COMPONENT_CUSTOM_ID, FILE_UPLOAD_MAX,
    LABEL_TEXT, MEDIA_DESCRIPTION_MAX, MEDIA_GALLERY_ITEMS, RADIO_OPTIONS, SELECT_OPTION_TEXT,
    SELECT_OPTIONS, SELECT_PLACEHOLDER_MAX, TEXT_INPUT_MAX, TEXT_INPUT_PLACEHOLDER_MAX,
};

/// The component's `id`, when given.
pub(super) const fn id(c: &Component) -> Option<u32> {
    match c {
        Component::ActionRow(x) => x.id,
        Component::Button(x) => x.id,
        Component::StringSelect(x) => x.id,
        Component::TextInput(x) => x.id,
        Component::UserSelect(x)
        | Component::RoleSelect(x)
        | Component::MentionableSelect(x)
        | Component::ChannelSelect(x) => x.id,
        Component::Section(x) => x.id,
        Component::TextDisplay(x) => x.id,
        Component::Thumbnail(x) => x.id,
        Component::MediaGallery(x) => x.id,
        Component::File(x) => x.id,
        Component::Separator(x) => x.id,
        Component::Container(x) => x.id,
        Component::Label(x) => x.id,
        Component::FileUpload(x) => x.id,
        Component::RadioGroup(x) => x.id,
        Component::CheckboxGroup(x) => x.id,
        Component::Checkbox(x) => x.id,
    }
}

/// 1–100 bytes.
pub(in crate::command::object::component) fn custom_id(value: &str) -> Result<(), BodyError> {
    let (min, max) = COMPONENT_CUSTOM_ID;
    if value.len() > max {
        Err(BodyError::too_large("components.custom_id", max))
    } else if value.len() < min {
        Err(BodyError::bad("components.custom_id", "is empty"))
    } else {
        Ok(())
    }
}

fn opt_emoji(value: Option<&str>) -> Result<(), BodyError> {
    value.map_or(Ok(()), |e| check::emoji("components.emoji", e))
}

/// `min ≤ max`, `max ≤ cap`, `min ≤ cap_min`.
fn bounds(
    min: Option<u32>,
    max: Option<u32>,
    (dmin, dmax): (u32, u32),
    cap: u32,
) -> Result<(), BodyError> {
    let (lo, hi) = (min.unwrap_or(dmin), max.unwrap_or(dmax));
    check::range("components.max_values", hi, 1, cap)?;
    check::range("components.min_values", lo, 0, hi)
}

fn options(list: &[SelectOption], (min, max): (usize, usize)) -> Result<(), BodyError> {
    check::count("components.options", list.len(), max)?;
    if list.len() < min {
        return Err(BodyError::bad(
            "components.options",
            format!("needs at least {min}"),
        ));
    }
    check::unique("components.options.value", list.iter().map(|o| &o.value))?;
    for o in list {
        check::text(
            "components.options.label",
            &o.label,
            (1, SELECT_OPTION_TEXT),
        )?;
        check::text(
            "components.options.value",
            &o.value,
            (1, SELECT_OPTION_TEXT),
        )?;
        check::opt_text(
            "components.options.description",
            o.description.as_deref(),
            (0, SELECT_OPTION_TEXT),
        )?;
        opt_emoji(o.emoji.as_deref())?;
    }
    Ok(())
}

/// `required` only in a modal, `disabled` never in one.
fn placement(required: Option<bool>, disabled: bool, in_modal: bool) -> Result<(), BodyError> {
    if required.is_some() && !in_modal {
        return Err(BodyError::bad("components.required", "only in a modal"));
    }
    if disabled && in_modal {
        return Err(BodyError::bad("components.disabled", "not in a modal"));
    }
    Ok(())
}

fn entity(
    s: &EntitySelect,
    kinds: &[DefaultValueKind],
    channels: bool,
    in_modal: bool,
) -> Result<(), BodyError> {
    placement(s.required, s.disabled, in_modal)?;
    check::opt_text(
        "components.placeholder",
        s.placeholder.as_deref(),
        (0, SELECT_PLACEHOLDER_MAX),
    )?;
    let cap = u32::try_from(SELECT_OPTIONS).unwrap_or(u32::MAX);
    bounds(s.min_values, s.max_values, (1, 1), cap)?;
    if s.default_values.len() > s.max_values.unwrap_or(1) as usize {
        return Err(BodyError::bad(
            "components.default_values",
            "more than max_values",
        ));
    }
    for d in &s.default_values {
        let ok = kinds.contains(&d.kind) && crate::b64::decode_array::<16>(&d.id).is_ok();
        if !ok {
            return Err(BodyError::bad(
                "components.default_values",
                "wrong id or type",
            ));
        }
    }
    if !channels && !s.channel_types.is_empty() {
        return Err(BodyError::bad(
            "components.channel_types",
            "only on a channel select",
        ));
    }
    Ok(())
}

/// Checks one component's own fields; returns the text-display scalars it adds.
pub(super) fn check(c: &Component, in_modal: bool) -> Result<usize, BodyError> {
    use DefaultValueKind::{Channel, Role, User};
    if let Some(id) = c.custom_id() {
        custom_id(id)?;
    }
    match c {
        Component::Button(b) => {
            check::opt_text(
                "components.label",
                b.label.as_deref(),
                (1, BUTTON_LABEL_MAX),
            )?;
            opt_emoji(b.emoji.as_deref())?;
            if b.label.is_none() && b.emoji.is_none() {
                return Err(BodyError::bad(
                    "components.label",
                    "a button needs a label or an emoji",
                ));
            }
            match (b.style, &b.custom_id, &b.url) {
                (ButtonStyle::Link, None, Some(url)) => link("components.url", url)?,
                (ButtonStyle::Link, ..) => {
                    return Err(BodyError::bad(
                        "components.url",
                        "a link button has a url and no custom_id",
                    ));
                }
                (_, Some(_), None) => {}
                _ => {
                    return Err(BodyError::bad(
                        "components.custom_id",
                        "a button has a custom_id and no url",
                    ));
                }
            }
        }
        Component::StringSelect(s) => {
            placement(s.required, s.disabled, in_modal)?;
            options(&s.options, (1, SELECT_OPTIONS))?;
            check::opt_text(
                "components.placeholder",
                s.placeholder.as_deref(),
                (0, SELECT_PLACEHOLDER_MAX),
            )?;
            let cap = u32::try_from(s.options.len()).unwrap_or(u32::MAX);
            bounds(s.min_values, s.max_values, (1, 1), cap)?;
        }
        Component::UserSelect(s) => entity(s, &[User], false, in_modal)?,
        Component::RoleSelect(s) => entity(s, &[Role], false, in_modal)?,
        Component::MentionableSelect(s) => entity(s, &[User, Role], false, in_modal)?,
        Component::ChannelSelect(s) => entity(s, &[Channel], true, in_modal)?,
        Component::TextInput(t) => {
            let max = t.max_length.unwrap_or(TEXT_INPUT_MAX);
            check::range("components.max_length", max, 1, TEXT_INPUT_MAX)?;
            check::range("components.min_length", t.min_length.unwrap_or(0), 0, max)?;
            check::opt_text(
                "components.value",
                t.value.as_deref(),
                (0, TEXT_INPUT_MAX as usize),
            )?;
            check::opt_text(
                "components.placeholder",
                t.placeholder.as_deref(),
                (0, TEXT_INPUT_PLACEHOLDER_MAX),
            )?;
        }
        Component::TextDisplay(t) => {
            check::text(
                "components.content",
                &t.content,
                (1, crate::limits::TEXT_DISPLAY_TOTAL),
            )?;
            return Ok(t.content.chars().count());
        }
        Component::Thumbnail(t) => {
            check::opt_text(
                "components.description",
                t.description.as_deref(),
                (0, MEDIA_DESCRIPTION_MAX),
            )?;
        }
        Component::MediaGallery(g) => {
            let (min, max) = MEDIA_GALLERY_ITEMS;
            check::count("components.items", g.items.len(), max)?;
            if g.items.len() < min {
                return Err(BodyError::bad(
                    "components.items",
                    "a gallery needs a picture",
                ));
            }
            for i in &g.items {
                check::opt_text(
                    "components.items.description",
                    i.description.as_deref(),
                    (0, MEDIA_DESCRIPTION_MAX),
                )?;
            }
        }
        Component::Separator(s) => {
            if let Some(spacing) = s.spacing {
                check::range("components.spacing", spacing, 1, 2)?;
            }
        }
        Component::Container(b) => {
            if let Some(color) = b.accent_color {
                check::range("components.accent_color", color, 0, COLOR_MAX)?;
            }
        }
        Component::Label(l) => {
            check::text("components.label", &l.label, (1, LABEL_TEXT.0))?;
            check::opt_text(
                "components.description",
                l.description.as_deref(),
                (0, LABEL_TEXT.1),
            )?;
        }
        Component::FileUpload(f) => bounds(f.min_values, f.max_values, (1, 1), FILE_UPLOAD_MAX)?,
        Component::RadioGroup(r) => options(&r.options, RADIO_OPTIONS)?,
        Component::CheckboxGroup(g) => {
            options(&g.options, CHECKBOX_OPTIONS)?;
            let n = u32::try_from(g.options.len()).unwrap_or(u32::MAX);
            bounds(g.min_values, g.max_values, (0, n), n)?;
        }
        Component::ActionRow(_)
        | Component::Section(_)
        | Component::File(_)
        | Component::Checkbox(_) => {}
    }
    Ok(0)
}
