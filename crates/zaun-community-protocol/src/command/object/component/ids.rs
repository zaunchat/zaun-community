//! Component `id`s (§8.14): unique in a message or modal, assigned by the host when absent.

use std::collections::BTreeSet;

use super::Component;

impl Component {
    /// The component's `id`, if set.
    #[must_use]
    pub fn id(&self) -> Option<u32> {
        match self {
            Self::ActionRow(c) => c.id,
            Self::Button(c) => c.id,
            Self::StringSelect(c) => c.id,
            Self::TextInput(c) => c.id,
            Self::UserSelect(c)
            | Self::RoleSelect(c)
            | Self::MentionableSelect(c)
            | Self::ChannelSelect(c) => c.id,
            Self::Section(c) => c.id,
            Self::TextDisplay(c) => c.id,
            Self::Thumbnail(c) => c.id,
            Self::MediaGallery(c) => c.id,
            Self::File(c) => c.id,
            Self::Separator(c) => c.id,
            Self::Container(c) => c.id,
            Self::Label(c) => c.id,
            Self::FileUpload(c) => c.id,
            Self::RadioGroup(c) => c.id,
            Self::CheckboxGroup(c) => c.id,
            Self::Checkbox(c) => c.id,
        }
    }

    fn id_slot(&mut self) -> &mut Option<u32> {
        match self {
            Self::ActionRow(c) => &mut c.id,
            Self::Button(c) => &mut c.id,
            Self::StringSelect(c) => &mut c.id,
            Self::TextInput(c) => &mut c.id,
            Self::UserSelect(c)
            | Self::RoleSelect(c)
            | Self::MentionableSelect(c)
            | Self::ChannelSelect(c) => &mut c.id,
            Self::Section(c) => &mut c.id,
            Self::TextDisplay(c) => &mut c.id,
            Self::Thumbnail(c) => &mut c.id,
            Self::MediaGallery(c) => &mut c.id,
            Self::File(c) => &mut c.id,
            Self::Separator(c) => &mut c.id,
            Self::Container(c) => &mut c.id,
            Self::Label(c) => &mut c.id,
            Self::FileUpload(c) => &mut c.id,
            Self::RadioGroup(c) => &mut c.id,
            Self::CheckboxGroup(c) => &mut c.id,
            Self::Checkbox(c) => &mut c.id,
        }
    }

    /// The nested components, mutably, in the order of [`children`](Self::children).
    fn children_mut(&mut self) -> Vec<&mut Self> {
        match self {
            Self::ActionRow(r) => r.components.iter_mut().collect(),
            Self::Container(c) => c.components.iter_mut().collect(),
            Self::Section(s) => s
                .components
                .iter_mut()
                .chain(std::iter::once(s.accessory.as_mut()))
                .collect(),
            Self::Label(l) => vec![l.component.as_mut()],
            _ => Vec::new(),
        }
    }
}

/// Gives every component without an `id` (nested ones included) the smallest number from 1
/// that no component of `list` holds, in document order, as Discord does (§8.14: "assigned
/// by the host when absent").
pub fn assign_ids(list: &mut [Component]) {
    let mut taken = BTreeSet::new();
    collect(list, &mut taken);
    let mut next = 1u32;
    fill(list, &mut taken, &mut next);
}

fn collect(list: &[Component], taken: &mut BTreeSet<u32>) {
    for c in list {
        if let Some(id) = c.id() {
            taken.insert(id);
        }
        for child in c.children() {
            collect(std::slice::from_ref(child), taken);
        }
    }
}

fn fill(list: &mut [Component], taken: &mut BTreeSet<u32>, next: &mut u32) {
    for c in list {
        if c.id().is_none() {
            while taken.contains(next) {
                *next = next.saturating_add(1);
            }
            *c.id_slot() = Some(*next);
            taken.insert(*next);
        }
        for child in c.children_mut() {
            fill(std::slice::from_mut(child), taken, next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_ids_are_numbered_around_the_given_ones() {
        let mut list: Vec<Component> = serde_json::from_value(serde_json::json!([
            {"type": 1, "components": [
                {"type": 2, "style": 1, "label": "a", "custom_id": "a", "id": 2},
                {"type": 2, "style": 1, "label": "b", "custom_id": "b"}
            ]},
            {"type": 1, "id": 1, "components": [
                {"type": 2, "style": 1, "label": "c", "custom_id": "c"}
            ]}
        ]))
        .unwrap();
        assign_ids(&mut list);
        let ids: Vec<Option<u32>> = vec![
            list[0].id(),
            list[0].children()[0].id(),
            list[0].children()[1].id(),
            list[1].id(),
            list[1].children()[0].id(),
        ];
        assert_eq!(ids, [Some(3), Some(2), Some(4), Some(1), Some(5)]);
    }
}
