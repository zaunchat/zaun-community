//! Live presence (specification §10.5): each connected member's status and activity, in
//! memory only, never stored. Others see `invisible` as `offline`, without an activity.

use std::collections::HashMap;

use zaun_community_protocol::command::object::Activity;
use zaun_community_protocol::command::signal::PresenceStatus;
use zaun_community_protocol::event::PresenceSignal;
use zaun_community_protocol::ids::{CommunityId, MemberId};

/// The presences of one engine.
#[derive(Debug, Default)]
pub struct Presences {
    map: HashMap<(CommunityId, MemberId), (PresenceStatus, Option<Activity>)>,
}

/// What everyone else sees of `(status, activity)`.
fn public(m: MemberId, status: PresenceStatus, activity: Option<&Activity>) -> PresenceSignal {
    let status = status.public();
    PresenceSignal {
        member_id: m,
        status,
        activity: (status != PresenceStatus::Offline)
            .then(|| activity.cloned())
            .flatten(),
    }
}

impl Presences {
    /// Records what `m` sent (a client's `offline` means `invisible`); returns what others see.
    pub fn set(
        &mut self,
        c: CommunityId,
        m: MemberId,
        status: PresenceStatus,
        activity: Option<Activity>,
    ) -> PresenceSignal {
        let status = match status {
            PresenceStatus::Offline => PresenceStatus::Invisible,
            other => other,
        };
        let shown = public(m, status, activity.as_ref());
        self.map.insert((c, m), (status, activity));
        shown
    }

    /// Forgets `m` (its connection closed). Returns the `offline` presence to announce when
    /// others could see it before.
    pub fn remove(&mut self, c: CommunityId, m: MemberId) -> Option<PresenceSignal> {
        let (status, _) = self.map.remove(&(c, m))?;
        (status.public() != PresenceStatus::Offline)
            .then(|| public(m, PresenceStatus::Offline, None))
    }

    /// What others see of every member of `c` who is not offline.
    #[must_use]
    pub fn list(&self, c: CommunityId) -> Vec<PresenceSignal> {
        let mut out: Vec<PresenceSignal> = self
            .map
            .iter()
            .filter(|((cc, _), _)| *cc == c)
            .map(|((_, m), (s, a))| public(*m, *s, a.as_ref()))
            .filter(|p| p.status != PresenceStatus::Offline)
            .collect();
        out.sort_by_key(|p| p.member_id);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::command::object::ActivityType;

    #[test]
    fn invisible_is_offline_to_others() {
        let (c, m) = (
            CommunityId::from_bytes([1; 32]),
            MemberId::from_bytes([2; 16]),
        );
        let mut p = Presences::default();
        let game = Activity {
            kind: ActivityType::Playing,
            name: "chess".into(),
            details: None,
            state: None,
            url: None,
            started_at: None,
            emoji: None,
        };
        let shown = p.set(c, m, PresenceStatus::Dnd, Some(game.clone()));
        assert_eq!(
            (shown.status, shown.activity),
            (PresenceStatus::Dnd, Some(game.clone()))
        );
        assert_eq!(p.list(c).len(), 1);
        let hidden = p.set(c, m, PresenceStatus::Invisible, Some(game));
        assert_eq!(
            (hidden.status, hidden.activity),
            (PresenceStatus::Offline, None)
        );
        assert!(p.list(c).is_empty());
        assert!(p.remove(c, m).is_none(), "already offline to others");
        p.set(c, m, PresenceStatus::Online, None);
        assert_eq!(
            p.remove(c, m).map(|s| s.status),
            Some(PresenceStatus::Offline)
        );
    }
}
