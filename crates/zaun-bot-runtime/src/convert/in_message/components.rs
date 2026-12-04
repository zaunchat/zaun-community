//! Incoming message components (numeric `type` JSON → WIT), for the message a component
//! interaction came from and for history.

use serde_json::Value;

use super::super::{Read, kind_in};
use crate::bindings::zaun::bot::types::{
    ActionRow, Button, ButtonStyle, Component, Container, ContainerChild, DefaultValue,
    DefaultValueKind, EntityKind, EntitySelect, File, MediaGallery, MediaItem, RowItem, Section,
    SectionAccessory, SelectOption, Separator, SeparatorSpacing, StringSelect, TextDisplay,
    Thumbnail,
};

fn id(v: &Value) -> Option<u32> {
    v.opt_u64("id").and_then(|n| u32::try_from(n).ok())
}

fn small(v: &Value, key: &str) -> Option<u8> {
    v.opt_u64(key).and_then(|n| u8::try_from(n).ok())
}

fn kind(v: &Value) -> u64 {
    v.u64_of("type")
}

fn button(v: &Value) -> Button {
    let style = match v.u64_of("style") {
        2 => ButtonStyle::Secondary,
        3 => ButtonStyle::Success,
        4 => ButtonStyle::Danger,
        5 => ButtonStyle::Link,
        _ => ButtonStyle::Primary,
    };
    Button {
        id: id(v),
        style,
        label: v.opt_str("label"),
        emoji: v.opt_str("emoji"),
        custom_id: v.opt_str("custom_id"),
        url: v.opt_str("url"),
        disabled: v.bool_of("disabled"),
    }
}

fn string_select(v: &Value) -> StringSelect {
    StringSelect {
        id: id(v),
        custom_id: v.str_of("custom_id"),
        options: v
            .list_of("options")
            .iter()
            .map(|o| SelectOption {
                label: o.str_of("label"),
                value: o.str_of("value"),
                description: o.opt_str("description"),
                emoji: o.opt_str("emoji"),
                is_default: o.bool_of("default"),
            })
            .collect(),
        placeholder: v.opt_str("placeholder"),
        min_values: small(v, "min_values"),
        max_values: small(v, "max_values"),
        required: v.get("required").and_then(Value::as_bool),
        disabled: v.bool_of("disabled"),
    }
}

fn entity_select(v: &Value, kind: EntityKind) -> EntitySelect {
    let defaults = v
        .list_of("default_values")
        .iter()
        .map(|d| DefaultValue {
            id: d.str_of("id"),
            kind: match d.str_of("type").as_str() {
                "role" => DefaultValueKind::Role,
                "channel" => DefaultValueKind::Channel,
                _ => DefaultValueKind::User,
            },
        })
        .collect();
    EntitySelect {
        id: id(v),
        kind,
        custom_id: v.str_of("custom_id"),
        placeholder: v.opt_str("placeholder"),
        min_values: small(v, "min_values"),
        max_values: small(v, "max_values"),
        default_values: defaults,
        channel_types: v
            .list_of("channel_types")
            .iter()
            .map(|k| kind_in(Some(k)))
            .collect(),
        required: v.get("required").and_then(Value::as_bool),
        disabled: v.bool_of("disabled"),
    }
}

fn row(v: &Value) -> ActionRow {
    let items = v
        .list_of("components")
        .iter()
        .filter_map(|c| match kind(c) {
            2 => Some(RowItem::Button(button(c))),
            3 => Some(RowItem::StringSelect(string_select(c))),
            5 => Some(RowItem::EntitySelect(entity_select(c, EntityKind::User))),
            6 => Some(RowItem::EntitySelect(entity_select(c, EntityKind::Role))),
            7 => Some(RowItem::EntitySelect(entity_select(
                c,
                EntityKind::Mentionable,
            ))),
            8 => Some(RowItem::EntitySelect(entity_select(c, EntityKind::Channel))),
            _ => None,
        })
        .collect();
    ActionRow {
        id: id(v),
        components: items,
    }
}

fn text(v: &Value) -> TextDisplay {
    TextDisplay {
        id: id(v),
        content: v.str_of("content"),
    }
}

fn thumbnail(v: &Value) -> Thumbnail {
    Thumbnail {
        id: id(v),
        media: v.str_of("media"),
        description: v.opt_str("description"),
        spoiler: v.bool_of("spoiler"),
    }
}

fn section(v: &Value) -> Option<Section> {
    let accessory = v.get("accessory")?;
    let accessory = match kind(accessory) {
        2 => SectionAccessory::Button(button(accessory)),
        11 => SectionAccessory::Thumbnail(thumbnail(accessory)),
        _ => return None,
    };
    Some(Section {
        id: id(v),
        components: v.list_of("components").iter().map(text).collect(),
        accessory,
    })
}

fn gallery(v: &Value) -> MediaGallery {
    let items = v
        .list_of("items")
        .iter()
        .map(|i| MediaItem {
            media: i.str_of("media"),
            description: i.opt_str("description"),
            spoiler: i.bool_of("spoiler"),
        })
        .collect();
    MediaGallery { id: id(v), items }
}

fn separator(v: &Value) -> Separator {
    let spacing = if v.u64_of("spacing") == 2 {
        SeparatorSpacing::Large
    } else {
        SeparatorSpacing::Small
    };
    Separator {
        id: id(v),
        divider: v.get("divider").and_then(Value::as_bool).unwrap_or(true),
        spacing,
    }
}

fn file(v: &Value) -> File {
    File {
        id: id(v),
        file: v.str_of("file"),
        spoiler: v.bool_of("spoiler"),
    }
}

fn child(v: &Value) -> Option<ContainerChild> {
    Some(match kind(v) {
        1 => ContainerChild::ActionRow(row(v)),
        9 => ContainerChild::Section(section(v)?),
        10 => ContainerChild::TextDisplay(text(v)),
        12 => ContainerChild::MediaGallery(gallery(v)),
        13 => ContainerChild::File(file(v)),
        14 => ContainerChild::Separator(separator(v)),
        _ => return None,
    })
}

/// A message's top-level components.
pub(crate) fn top(list: &[Value]) -> Vec<Component> {
    list.iter()
        .filter_map(|v| {
            Some(match kind(v) {
                17 => Component::Container(Container {
                    id: id(v),
                    components: v.list_of("components").iter().filter_map(child).collect(),
                    accent_color: v
                        .opt_u64("accent_color")
                        .and_then(|n| u32::try_from(n).ok()),
                    spoiler: v.bool_of("spoiler"),
                }),
                _ => match child(v)? {
                    ContainerChild::ActionRow(r) => Component::ActionRow(r),
                    ContainerChild::TextDisplay(t) => Component::TextDisplay(t),
                    ContainerChild::Section(s) => Component::Section(s),
                    ContainerChild::MediaGallery(g) => Component::MediaGallery(g),
                    ContainerChild::File(f) => Component::File(f),
                    ContainerChild::Separator(s) => Component::Separator(s),
                },
            })
        })
        .collect()
}
