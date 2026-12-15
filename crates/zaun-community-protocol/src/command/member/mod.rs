//! Member commands (specification §8.3). Most respond with a
//! [`Member`](super::object::Member) or `{}`. Paged lists answer with `next?`, the `after`
//! of the next page, absent on the last page (§8.3).

mod avatar;
mod ban;
mod bans;
mod get;
mod get_many;
mod kick;
mod list;
mod permissions;
mod profile;
mod roles;
mod timeout;
mod unban;
mod update;

pub use avatar::{AvatarImage, AvatarReset, AvatarSet, AvatarUpload};
pub use ban::{BAN_TARGETS_MAX, BanDone, BanMember, BanRefusal, BanRefused, Banned};
pub use bans::{BanPage, Bans};
pub use get::Get;
pub use get_many::{GET_MANY_MAX, GetMany, Members};
pub use kick::Kick;
pub use list::{List, MEMBER_QUERY_MAX, MemberOrder, Page};
pub use permissions::{MemberPermissions, PermissionsOf};
pub(crate) use profile::check_banner;
pub use profile::{BannerUpload, ProfileReset, ProfileSet};
pub use roles::RolesUpdate;
pub use timeout::Timeout;
pub use unban::Unban;
pub use update::Update;
