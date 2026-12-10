//! What a message weighs (specification §12 "Rate limits"): links beyond the second cost one
//! more `messages` token each (at most [`LINKS_EXTRA_MAX`] more), and mentions cost by reach:
//! a member 1, a role [`ROLE_MENTION`], `@everyone` [`EVERYONE_MENTION`]. A long message costs
//! what a short one does: pasting text is normal.

use zaun_community_protocol::command::object::Mentions;

/// Links a message carries at no extra cost.
pub const LINKS_FREE: usize = 2;
/// The most extra tokens links add.
pub const LINKS_EXTRA_MAX: usize = 8;
/// `mentions` tokens of one role mention.
pub const ROLE_MENTION: usize = 5;
/// `mentions` tokens of `@everyone`.
pub const EVERYONE_MENTION: usize = 20;
/// Live members one host token of a message stands for.
pub const FANOUT_PER_TOKEN: u32 = 500;
/// The most host tokens one message costs.
pub const FANOUT_MAX: u32 = 20;

/// The `messages` tokens of a message with `content`.
#[must_use]
pub fn message(content: Option<&str>) -> usize {
    let links = content.map_or(0, |t| t.matches("://").count());
    1 + links.saturating_sub(LINKS_FREE).min(LINKS_EXTRA_MAX)
}

/// The `mentions` tokens of `m`.
#[must_use]
pub fn mentions(m: Option<&Mentions>) -> usize {
    m.map_or(0, |m| {
        m.members.len() + m.roles.len() * ROLE_MENTION + usize::from(m.everyone) * EVERYONE_MENTION
    })
}

/// The host tokens of a message to a community with `live` members online.
#[must_use]
pub const fn host(live: u32) -> u32 {
    let w = 1 + live / FANOUT_PER_TOKEN;
    if w > FANOUT_MAX { FANOUT_MAX } else { w }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_costs_what_a_short_one_does_but_links_add_up() {
        assert_eq!(message(Some(&"word ".repeat(800))), 1);
        assert_eq!(
            message(Some("see https://a.example and https://b.example")),
            1
        );
        let spam = "https://x.example ".repeat(30);
        assert_eq!(message(Some(&spam)), 1 + LINKS_EXTRA_MAX);
        assert_eq!(message(None), 1);
    }

    #[test]
    fn a_message_to_many_online_members_costs_the_host_more() {
        assert_eq!(host(0), 1);
        assert_eq!(host(499), 1);
        assert_eq!(host(10_000), 21.min(FANOUT_MAX));
        assert_eq!(host(1_000_000), FANOUT_MAX);
    }
}
