//! A hosted bot's upload is kept without `KEEP_FILES` (specification §8.5): the bot runs on the
//! host and has no file servers of its own. A member without the bit is refused the same upload.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{connect_bot, dev_policy, install, manifest, net, package};
use serde_json::json;
use support::{code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::crypto::content_hash;

#[test]
fn a_hosted_bots_upload_is_kept_without_keep_files_and_a_members_is_not() {
    let (mut net, files) = net(dev_policy());
    let mut f = community(&mut net, "botfiles", 1);
    let ch = f.general;
    let c = f.owner.community.unwrap();
    let app = "org.example.files";
    let bits = (P::VIEW_CHANNEL | P::SEND_MESSAGES | P::ATTACH_FILES).bits();
    let v1 = package(app, "1.0.0", None, &manifest(app, "1.0.0", bits, json!({})));
    let card = ok(&install(&mut net, &files, &mut f.owner, ch, &v1, json!({})));
    let mut bot = connect_bot(&mut net, &card, c);
    let body = json!({"name": "a.txt", "size": 3, "mime": "text/plain",
        "sha3_256": zaun_community_protocol::b64::encode(&content_hash(b"abc")), "keep": true});
    ok(&bot.call(&mut net, "attachment.upload", Some(ch), body.clone()));
    let refused = f.members[0].call(&mut net, "attachment.upload", Some(ch), body);
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(
        refused["error"]["missing"],
        P::KEEP_FILES.bits().to_string()
    );
}
