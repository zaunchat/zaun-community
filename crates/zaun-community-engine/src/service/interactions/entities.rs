//! Resolving the ids an interaction names (option values, select values, targets) into the
//! objects the bot receives (`resolved`, §8.14). Every id must be something the invoker may
//! see; anything else is `BAD_REQUEST`, so nothing hidden is revealed by the error.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Resolved;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MemberId, MessageId, RoleId};
use zaun_community_protocol::model::{ChannelKind, MembershipState};

use crate::repo::attachments::State;
use crate::repo::{attachments, members, messages, roles};
use crate::service::common::views;
use crate::service::messages::history::readable;
use crate::service::{Actor, ChannelView, Ctx, ServiceError};

/// Looks ids up for one invoker and collects what it found.
pub(crate) struct Lookup<'c, 'a> {
    ctx: &'c Ctx<'a>,
    invoker: &'c Actor,
    pub resolved: Resolved,
}

fn bad(field: &str) -> ServiceError {
    ErrorBody::bad_request(Some(field)).into()
}

impl<'c, 'a> Lookup<'c, 'a> {
    pub(crate) fn new(ctx: &'c Ctx<'a>, invoker: &'c Actor) -> Self {
        Self {
            ctx,
            invoker,
            resolved: Resolved::default(),
        }
    }

    /// An admitted member.
    pub(crate) fn member(&mut self, text: &str, field: &str) -> Result<MemberId, ServiceError> {
        let id = MemberId::from_b64(text).map_err(|_| bad(field))?;
        let c = self.invoker.community;
        let rec = members::get(self.ctx.tx, c, id)?
            .filter(|r| {
                matches!(
                    r.state,
                    MembershipState::Probation | MembershipState::Active
                )
            })
            .ok_or_else(|| bad(field))?;
        self.resolved
            .members
            .insert(id, views::member(self.ctx.tx, c, &rec, false)?);
        Ok(id)
    }

    /// A role.
    pub(crate) fn role(&mut self, text: &str, field: &str) -> Result<RoleId, ServiceError> {
        let id = RoleId::from_b64(text).map_err(|_| bad(field))?;
        let rec = roles::get(self.ctx.tx, self.invoker.community, id)?.ok_or_else(|| bad(field))?;
        self.resolved.roles.insert(id, views::role(&rec));
        Ok(id)
    }

    /// A member or a role.
    pub(crate) fn mentionable(&mut self, text: &str, field: &str) -> Result<(), ServiceError> {
        if self.member(text, field).is_ok() {
            return Ok(());
        }
        self.role(text, field).map(|_| ())
    }

    /// A channel the invoker can view, of one of `kinds` (any when empty).
    pub(crate) fn channel(
        &mut self,
        text: &str,
        kinds: &[ChannelKind],
        field: &str,
    ) -> Result<ChannelId, ServiceError> {
        let id = ChannelId::from_b64(text).map_err(|_| bad(field))?;
        let view = ChannelView::load(self.ctx.tx, self.invoker.community, id)?
            .filter(|v| v.visible_to(self.invoker, self.ctx.now_ms))
            .ok_or_else(|| bad(field))?;
        if !kinds.is_empty() && !kinds.contains(&view.rec.kind) {
            return Err(bad(field));
        }
        self.resolved
            .channels
            .insert(id, views::channel(&view, None));
        Ok(id)
    }

    /// A file the invoker uploaded to `view`'s channel, stored and on no message yet.
    pub(crate) fn attachment(
        &mut self,
        text: &str,
        view: &ChannelView,
        field: &str,
    ) -> Result<AttachmentId, ServiceError> {
        let id = AttachmentId::from_b64(text).map_err(|_| bad(field))?;
        let rec = attachments::get(self.ctx.tx, self.invoker.community, id)?
            .filter(|r| r.uploader == self.invoker.id() && r.channel == view.id())
            .filter(|r| r.state == State::Stored && r.message.is_none())
            .ok_or_else(|| bad(field))?;
        self.resolved.attachments.insert(id, rec.object());
        Ok(id)
    }

    /// A live message of `view`'s channel the invoker may read (`READ_MESSAGE_HISTORY` and
    /// the history rules); `viewer` is who the message object is rendered for.
    pub(crate) fn message(
        &mut self,
        text: &str,
        view: &ChannelView,
        viewer: MemberId,
        field: &str,
    ) -> Result<messages::MessageRecord, ServiceError> {
        let id = MessageId::from_b64(text).map_err(|_| bad(field))?;
        let m = self.readable_message(id, view)?.ok_or_else(|| bad(field))?;
        let obj = views::message(self.ctx.tx, self.invoker.community, &m, viewer)?;
        self.resolved.messages.insert(id, obj);
        Ok(m)
    }

    /// Message `id` of `view`'s channel when the invoker may read it.
    pub(crate) fn readable_message(
        &self,
        id: MessageId,
        view: &ChannelView,
    ) -> Result<Option<messages::MessageRecord>, ServiceError> {
        let chp = self
            .invoker
            .resolver(self.ctx.now_ms)
            .channel(&view.input());
        if !chp
            .effective
            .contains(Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY)
        {
            return Ok(None);
        }
        let Some(m) = messages::get(self.ctx.tx, self.invoker.community, id)? else {
            return Ok(None);
        };
        if m.channel_id != view.id() || !readable(self.ctx, self.invoker, view, &m)? {
            return Ok(None);
        }
        Ok(Some(m))
    }
}
