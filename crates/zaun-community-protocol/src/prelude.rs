//! The items nearly every command body and event body needs: `use crate::prelude::*;`.

pub(crate) use serde::{Deserialize, Serialize};

pub(crate) use crate::bits::Permissions;
pub(crate) use crate::command::{BodyError, Validate, check};
pub(crate) use crate::ids::{BotId, ChannelId, CommunityId, MemberId, MessageId, RoleId};
pub(crate) use crate::json::Patch;
pub(crate) use crate::limits::{PAGE_LARGE, PAGE_SMALL};
