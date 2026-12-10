//! Outgoing components and modals, in the protocol's numeric-`type` JSON (§8.14).

use crate::prelude::*;

use crate::bindings::zaun::bot::types::{
    ActionRow, Button, ButtonStyle, ChoiceOption, Component, ContainerChild, DefaultValueKind,
    EntityKind, EntitySelect, LabelChild, MediaGallery, Modal, ModalItem, RowItem, Section,
    SectionAccessory, SelectOption, Separator, SeparatorSpacing, StringSelect, TextDisplay,
    TextInputStyle, Thumbnail,
};
use crate::convert::kind_out;

fn typed(kind: u8, id: Option<u32>) -> Obj {
    Obj::new().set("type", kind).opt("id", id)
}

fn button(b: &Button) -> Value {
    let style: u8 = match b.style {
        ButtonStyle::Primary => 1,
        ButtonStyle::Secondary => 2,
        ButtonStyle::Success => 3,
        ButtonStyle::Danger => 4,
        ButtonStyle::Link => 5,
    };
    typed(2, b.id)
        .set("style", style)
        .opt("label", b.label.clone())
        .opt("emoji", b.emoji.clone())
        .opt("custom_id", b.custom_id.clone())
        .opt("url", b.url.clone())
        .flag("disabled", b.disabled)
        .into()
}

fn option(o: &SelectOption) -> Value {
    Obj::new()
        .set("label", o.label.clone())
        .set("value", o.value.clone())
        .opt("description", o.description.clone())
        .opt("emoji", o.emoji.clone())
        .flag("default", o.is_default)
        .into()
}

fn choice(o: &ChoiceOption) -> Value {
    Obj::new()
        .set("label", o.label.clone())
        .set("value", o.value.clone())
        .opt("description", o.description.clone())
        .into()
}

fn string_select(s: &StringSelect) -> Value {
    typed(3, s.id)
        .set("custom_id", s.custom_id.clone())
        .set("options", s.options.iter().map(option).collect::<Vec<_>>())
        .opt("placeholder", s.placeholder.clone())
        .opt("min_values", s.min_values)
        .opt("max_values", s.max_values)
        .opt("required", s.required)
        .flag("disabled", s.disabled)
        .into()
}

fn entity_select(s: &EntitySelect) -> Value {
    let kind: u8 = match s.kind {
        EntityKind::User => 5,
        EntityKind::Role => 6,
        EntityKind::Mentionable => 7,
        EntityKind::Channel => 8,
    };
    let defaults = s
        .default_values
        .iter()
        .map(|d| {
            let t = match d.kind {
                DefaultValueKind::User => "user",
                DefaultValueKind::Role => "role",
                DefaultValueKind::Channel => "channel",
            };
            serde_json::json!({ "id": d.id, "type": t })
        })
        .collect();
    typed(kind, s.id)
        .set("custom_id", s.custom_id.clone())
        .opt("placeholder", s.placeholder.clone())
        .opt("min_values", s.min_values)
        .opt("max_values", s.max_values)
        .list("default_values", defaults)
        .list(
            "channel_types",
            s.channel_types.iter().map(|k| kind_out(k)).collect(),
        )
        .opt("required", s.required)
        .flag("disabled", s.disabled)
        .into()
}

fn row(r: &ActionRow) -> Value {
    let items = r
        .components
        .iter()
        .map(|i| match i {
            RowItem::Button(b) => button(b),
            RowItem::StringSelect(s) => string_select(s),
            RowItem::EntitySelect(s) => entity_select(s),
        })
        .collect::<Vec<_>>();
    typed(1, r.id).set("components", items).into()
}

fn text(t: &TextDisplay) -> Value {
    typed(10, t.id).set("content", t.content.clone()).into()
}

fn thumbnail(t: &Thumbnail) -> Value {
    typed(11, t.id)
        .set("media", t.media.clone())
        .opt("description", t.description.clone())
        .flag("spoiler", t.spoiler)
        .into()
}

fn section(s: &Section) -> Value {
    let accessory = match &s.accessory {
        SectionAccessory::Button(b) => button(b),
        SectionAccessory::Thumbnail(t) => thumbnail(t),
    };
    typed(9, s.id)
        .set(
            "components",
            s.components.iter().map(text).collect::<Vec<_>>(),
        )
        .set("accessory", accessory)
        .into()
}

fn gallery(g: &MediaGallery) -> Value {
    let items = g
        .items
        .iter()
        .map(|i| {
            Obj::new()
                .set("media", i.media.clone())
                .opt("description", i.description.clone())
                .flag("spoiler", i.spoiler)
                .into()
        })
        .collect::<Vec<Value>>();
    typed(12, g.id).set("items", items).into()
}

fn separator(s: &Separator) -> Value {
    let spacing: u8 = match s.spacing {
        SeparatorSpacing::Small => 1,
        SeparatorSpacing::Large => 2,
    };
    typed(14, s.id)
        .set("divider", s.divider)
        .set("spacing", spacing)
        .into()
}

fn child(c: &ContainerChild) -> Value {
    match c {
        ContainerChild::ActionRow(r) => row(r),
        ContainerChild::TextDisplay(t) => text(t),
        ContainerChild::Section(s) => section(s),
        ContainerChild::MediaGallery(g) => gallery(g),
        ContainerChild::File(f) => typed(13, f.id)
            .set("file", f.file.clone())
            .flag("spoiler", f.spoiler)
            .into(),
        ContainerChild::Separator(s) => separator(s),
    }
}

/// A top-level message component.
pub(crate) fn component(c: &Component) -> Value {
    match c {
        Component::ActionRow(r) => row(r),
        Component::TextDisplay(t) => text(t),
        Component::Section(s) => section(s),
        Component::MediaGallery(g) => gallery(g),
        Component::File(f) => typed(13, f.id)
            .set("file", f.file.clone())
            .flag("spoiler", f.spoiler)
            .into(),
        Component::Separator(s) => separator(s),
        Component::Container(b) => typed(17, b.id)
            .set(
                "components",
                b.components.iter().map(child).collect::<Vec<_>>(),
            )
            .opt("accent_color", b.accent_color)
            .flag("spoiler", b.spoiler)
            .into(),
    }
}

fn label_child(c: &LabelChild) -> Value {
    match c {
        LabelChild::TextInput(t) => typed(4, t.id)
            .set("custom_id", t.custom_id.clone())
            .set(
                "style",
                if matches!(t.style, TextInputStyle::Short) {
                    1
                } else {
                    2
                },
            )
            .opt("min_length", t.min_length)
            .opt("max_length", t.max_length)
            .opt("required", t.required)
            .opt("value", t.value.clone())
            .opt("placeholder", t.placeholder.clone())
            .into(),
        LabelChild::StringSelect(s) => string_select(s),
        LabelChild::EntitySelect(s) => entity_select(s),
        LabelChild::FileUpload(f) => typed(19, f.id)
            .set("custom_id", f.custom_id.clone())
            .opt("min_values", f.min_values)
            .opt("max_values", f.max_values)
            .opt("required", f.required)
            .into(),
        LabelChild::RadioGroup(r) => typed(21, r.id)
            .set("custom_id", r.custom_id.clone())
            .set("options", r.options.iter().map(choice).collect::<Vec<_>>())
            .opt("required", r.required)
            .into(),
        LabelChild::CheckboxGroup(g) => typed(22, g.id)
            .set("custom_id", g.custom_id.clone())
            .set("options", g.options.iter().map(choice).collect::<Vec<_>>())
            .opt("min_values", g.min_values)
            .opt("max_values", g.max_values)
            .opt("required", g.required)
            .into(),
        LabelChild::Checkbox(c) => typed(23, c.id)
            .set("custom_id", c.custom_id.clone())
            .flag("default", c.is_default)
            .into(),
    }
}

/// The `data` of a `MODAL` response.
pub(crate) fn modal(m: &Modal) -> Value {
    let items = m
        .components
        .iter()
        .map(|i| match i {
            ModalItem::Label(l) => typed(18, l.id)
                .set("label", l.label.clone())
                .opt("description", l.description.clone())
                .set("component", label_child(&l.component))
                .into(),
            ModalItem::TextDisplay(t) => text(t),
        })
        .collect::<Vec<Value>>();
    serde_json::json!({ "custom_id": m.custom_id, "title": m.title, "components": items })
}
