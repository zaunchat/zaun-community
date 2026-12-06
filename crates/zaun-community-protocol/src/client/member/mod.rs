//! Helpers for a member: a fresh community-scoped key (§6.1: never reused), its
//! registration for `invite.redeem` / `membership.request` (§4.4), invitation links
//! (§8.6), and following the community to a new host (`migration.reauth`).

mod link;
mod moved;
mod redeem;
mod register;
mod request;

pub use link::INVITE_LINK_PREFIX;
pub use link::InvitePayload;
pub use link::LinkError;
pub use moved::Moved;
pub use moved::ReauthTarget;
pub use moved::moved;
pub use moved::reauth_body;
pub use redeem::redeem_body;
pub use register::{RegistrationTarget, generate_member_key, registration};
pub use request::request_body;
