//! Finding components for interactions (§8.14).

use super::Component;

/// The enabled interactive component (button with a `custom_id`, or a select) with
/// `custom_id` among a message's components: what a `MESSAGE_COMPONENT` interaction may
/// name.
#[must_use]
pub fn find_interactive<'a>(components: &'a [Component], custom_id: &str) -> Option<&'a Component> {
    let mut stack: Vec<&Component> = components.iter().collect();
    while let Some(c) = stack.pop() {
        let enabled = match c {
            Component::Button(b) => !b.disabled && b.custom_id.is_some(),
            Component::StringSelect(s) => !s.disabled,
            Component::UserSelect(s)
            | Component::RoleSelect(s)
            | Component::MentionableSelect(s)
            | Component::ChannelSelect(s) => !s.disabled,
            _ => {
                stack.extend(c.children());
                continue;
            }
        };
        if enabled && c.custom_id() == Some(custom_id) {
            return Some(c);
        }
    }
    None
}

/// The input components of a modal (everything inside its labels), in order.
#[must_use]
pub fn modal_inputs(components: &[Component]) -> Vec<&Component> {
    components
        .iter()
        .filter_map(|c| match c {
            Component::Label(l) => Some(l.component.as_ref()),
            _ => None,
        })
        .collect()
}
