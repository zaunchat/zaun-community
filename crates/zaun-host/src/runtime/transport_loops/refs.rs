//! SimpleX friend ids as engine transport refs, and a round's texts grouped by friend.

use std::collections::HashMap;

use zaun_community_engine::transport::{Outbound, TransportRef};

use crate::log::Logger;

pub(super) fn transport_ref(friend: i64) -> TransportRef {
    TransportRef(friend.to_string())
}

pub(super) fn friend_id(to: &TransportRef) -> Option<i64> {
    to.0.parse().ok()
}

/// A round's texts grouped by connection: each connection's frames in order, connections in
/// the order of their first text (they are independent of each other). One map lookup per
/// text, so a round to 1 000 online members is not quadratic.
pub(super) fn by_friend(
    sends: impl IntoIterator<Item = Outbound>,
    log: Logger,
) -> Vec<(i64, Vec<String>)> {
    let mut groups: Vec<(i64, Vec<String>)> = Vec::new();
    let mut index: HashMap<i64, usize> = HashMap::new();
    for out in sends {
        let Some(friend) = friend_id(&out.to) else {
            log.warn(format_args!("dropping a text to a non-SimpleX connection"));
            continue;
        };
        match index.get(&friend) {
            Some(&i) => {
                if let Some((_, texts)) = groups.get_mut(i) {
                    texts.push(out.text);
                }
            }
            None => {
                index.insert(friend, groups.len());
                groups.push((friend, vec![out.text]));
            }
        }
    }
    groups
}
