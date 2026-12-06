//! What nearly every command handler needs, for `use crate::prelude::*;`: the handler context
//! and result, the error bodies, the actor and audiences, channel views, permissions, events
//! and ids. Everything else is imported by name.

pub(crate) use zaun_community_protocol::bits::Permissions;
pub(crate) use zaun_community_protocol::command::object::Empty;
pub(crate) use zaun_community_protocol::envelope::{ErrorBody, Reason};
pub(crate) use zaun_community_protocol::event::Event;
pub(crate) use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

pub(crate) use crate::service::{
    Actor, Audience, ChannelView, Ctx, Handled, ServiceError, not_yet, ok,
};
