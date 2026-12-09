//! The handler context: the transaction, the clock, the actor and its permission checks.
//! Event, audit and id helpers are in [`crate::service::common::emit`].

use rusqlite::Connection;
use zaun_community_protocol::ids::RngError;
use zaun_community_protocol::permissions::{
    Access, Denial, Party, Refusal, Requirement, Resolved, required,
};

use crate::prelude::*;
use crate::service::{
    EnvelopeInfo, HostInfo, LiveEvent, SessionChanges, SessionInfo, denial, refusal,
};

/// Everything a handler gets. See `HANDLERS.md`.
#[derive(Debug)]
pub struct Ctx<'a> {
    /// The command's transaction: every write goes through it.
    pub tx: &'a Connection,
    /// The host clock, read once per command.
    pub now_ms: u64,
    /// The host.
    pub host: &'a HostInfo,
    /// The envelope.
    pub envelope: &'a EnvelopeInfo,
    /// The connection.
    pub session: &'a SessionInfo,
    /// Connection changes to apply after commit.
    pub changes: SessionChanges,
    pub(crate) actor: Option<Actor>,
    pub(crate) live: Vec<LiveEvent>,
    /// The host operator acting on this community (`zaun-host bot …`): owner-equivalent for
    /// bot management, with `actor_id` null on events and audit entries.
    pub(crate) operator: Option<CommunityId>,
    /// The run of a held command after its review (§8.13 "Review"): publish, never hold.
    pub(crate) review: Option<crate::service::review::ReviewPass>,
}

impl<'a> Ctx<'a> {
    /// A context for one command; `actor` is the bound member, if any.
    #[must_use]
    pub fn new(
        tx: &'a Connection,
        now_ms: u64,
        host: &'a HostInfo,
        envelope: &'a EnvelopeInfo,
        session: &'a SessionInfo,
        actor: Option<Actor>,
    ) -> Self {
        Self {
            tx,
            now_ms,
            host,
            envelope,
            session,
            changes: SessionChanges::default(),
            actor,
            live: Vec::new(),
            operator: None,
            review: None,
        }
    }

    /// A context for the host operator acting on community `c` (no bound member).
    #[must_use]
    pub fn for_operator(
        tx: &'a Connection,
        now_ms: u64,
        host: &'a HostInfo,
        envelope: &'a EnvelopeInfo,
        session: &'a SessionInfo,
        c: CommunityId,
    ) -> Self {
        let mut ctx = Self::new(tx, now_ms, host, envelope, session, None);
        ctx.operator = Some(c);
        ctx
    }

    /// The community the host operator acts on, if this context is the operator's.
    #[must_use]
    pub const fn operator(&self) -> Option<CommunityId> {
        self.operator
    }

    /// Live events collected by [`Ctx::emit_live`].
    #[must_use]
    pub fn into_live(self) -> (SessionChanges, Vec<LiveEvent>) {
        (self.changes, self.live)
    }

    /// The bound member.
    ///
    /// # Errors
    /// `NOT_BOUND` on an unbound connection.
    pub fn actor(&self) -> Result<&Actor, ServiceError> {
        self.actor
            .as_ref()
            .ok_or_else(|| ErrorBody::not_bound().into())
    }

    /// The bound community.
    ///
    /// # Errors
    /// `NOT_BOUND`.
    pub fn community(&self) -> Result<CommunityId, ServiceError> {
        Ok(self.actor()?.community)
    }

    /// The actor as the hierarchy sees it.
    ///
    /// # Errors
    /// `NOT_BOUND`.
    pub fn party(&self) -> Result<Party, ServiceError> {
        Ok(self.actor()?.party(self.now_ms))
    }

    /// `cp(A)`.
    ///
    /// # Errors
    /// `NOT_BOUND`.
    pub fn cp(&self) -> Result<Resolved, ServiceError> {
        Ok(self.actor()?.resolver(self.now_ms).community())
    }

    /// Loads channel `ch` of the bound community; `NOT_FOUND` when it does not exist **or**
    /// the actor cannot view it (indistinguishable, §11).
    ///
    /// # Errors
    /// `NOT_FOUND`, `NOT_BOUND`, SQLite errors.
    pub fn visible_channel(&self, ch: ChannelId) -> Result<ChannelView, ServiceError> {
        let actor = self.actor()?;
        match ChannelView::load(self.tx, actor.community, ch)? {
            Some(view) if view.visible_to(actor, self.now_ms) => Ok(view),
            _ => Err(ErrorBody::not_found().into()),
        }
    }

    /// `chp(A, ch)`.
    ///
    /// # Errors
    /// `NOT_BOUND`.
    pub fn chp(&self, view: &ChannelView) -> Result<Resolved, ServiceError> {
        Ok(self.actor()?.resolver(self.now_ms).channel(&view.input()))
    }

    /// Checks the command's row of the permission table (permissions §6) in `channel`'s
    /// scope (or community-wide). `other`: the actor acts on another member's object;
    /// `conditional`: the conditional bits this body needs. Returns the resolved set.
    ///
    /// # Errors
    /// `FORBIDDEN` / `TIMED_OUT`, `NOT_BOUND`.
    pub fn require(
        &self,
        channel: Option<&ChannelView>,
        other: bool,
        conditional: Permissions,
    ) -> Result<Resolved, ServiceError> {
        let req = row(&self.envelope.kind)?;
        if !owner_admits(req, self.actor()?.is_owner) {
            return Err(ErrorBody::forbidden(None, None).into());
        }
        let resolved = match channel {
            Some(view) => self.chp(view)?,
            None => self.cp()?,
        };
        req.check(&resolved, other, conditional)
            .map_err(|d| self.deny(&d))?;
        Ok(resolved)
    }

    /// The error for a permission denial of the actor.
    #[must_use]
    pub fn deny(&self, d: &Denial) -> ServiceError {
        let until = self.actor.as_ref().and_then(|a| a.member.timeout_until);
        ServiceError::Reply(denial(d, until))
    }

    /// The error for a refused management check of the actor.
    #[must_use]
    pub fn refuse(&self, r: &Refusal) -> ServiceError {
        let until = self.actor.as_ref().and_then(|a| a.member.timeout_until);
        ServiceError::Reply(refusal(r, until))
    }

    /// A fresh random id: `ctx.new_id(MessageId::random)?`.
    ///
    /// # Errors
    /// `INTERNAL` when the CSPRNG fails.
    pub fn new_id<T>(&self, random: fn() -> Result<T, RngError>) -> Result<T, ServiceError> {
        Ok(random()?)
    }
}

/// The permission-table row of command `kind` (permissions §6). A command without one fails
/// closed: a handler that checks permissions for an unlisted command is a host bug, never a
/// grant.
fn row(kind: &str) -> Result<Requirement, ServiceError> {
    required(kind).ok_or_else(|| ServiceError::Internal(format!("no permission row for {kind}")))
}

/// Whether a row's `access` admits the actor: an owner-only row admits only the owner, whatever
/// its bits (permissions §6); the handlers check it too.
const fn owner_admits(req: Requirement, is_owner: bool) -> bool {
    !matches!(req.access, Access::Owner) || is_owner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_without_a_row_fails_closed() {
        assert!(matches!(
            row("no.such.command"),
            Err(ServiceError::Internal(_))
        ));
        assert!(row("message.send").is_ok());
    }

    #[test]
    fn an_owner_only_row_refuses_everyone_else() {
        let logs = row("bot.logs").unwrap();
        assert!(!owner_admits(logs, false));
        assert!(owner_admits(logs, true));
        // Bot management is a bit now (`MANAGE_BOTS`), not the owner's alone.
        assert!(owner_admits(row("bot.install").unwrap(), false));
        // A recovery (§4.6) may come from a member who is not the owner yet; the handler
        // decides.
        let publish = row("community.descriptor.publish").unwrap();
        assert!(owner_admits(publish, false));
        let send = row("message.send").unwrap();
        assert!(owner_admits(send, false));
    }
}
