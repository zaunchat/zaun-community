//! Encrypted channels (specification §8.18, ADR-0023), end to end through the engine with real
//! MLS clients: the host orders commits and stores what members sealed, and never reads it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::b64;
use zaun_community_protocol::crypto::mls::ds::group_id;
use zaun_community_protocol::crypto::mls::openmls::prelude::tls_codec::{
    Deserialize as _, Serialize as _,
};
use zaun_community_protocol::crypto::mls::openmls::prelude::*;
use zaun_community_protocol::crypto::mls::openmls_memory_storage::MemoryStorage;
use zaun_community_protocol::crypto::mls::{CIPHERSUITE, MemberSigner, MlsProvider, SealedBody};
use zaun_community_protocol::ids::{ChannelId, MemberId};

const CANARY: &str = "the-host-must-never-see-this";

/// One member's MLS side.
struct Mls {
    provider: MlsProvider<MemoryStorage>,
    group: Option<MlsGroup>,
}

impl Mls {
    fn new() -> Self {
        Self {
            provider: MlsProvider::new(MemoryStorage::default()),
            group: None,
        }
    }
}

fn id(who: &Client) -> MemberId {
    who.member.unwrap()
}

fn credential(who: &Client) -> CredentialWithKey {
    CredentialWithKey {
        credential: BasicCredential::new(id(who).as_bytes().to_vec()).into(),
        signature_key: who.key.public_key().as_bytes().to_vec().into(),
    }
}

fn wire(m: &MlsMessageOut) -> String {
    b64::encode(&m.tls_serialize_detached().unwrap())
}

fn bytes(v: &Value) -> Vec<u8> {
    b64::decode(v.as_str().unwrap()).unwrap()
}

fn key_package(who: &Client, mls: &Mls) -> String {
    let kp = KeyPackage::builder()
        .build(
            CIPHERSUITE,
            &mls.provider,
            &MemberSigner::new(&who.key),
            credential(who),
        )
        .unwrap();
    b64::encode(&kp.key_package().tls_serialize_detached().unwrap())
}

fn publish(net: &mut Net, who: &mut Client, mls: &Mls) {
    let kps: Vec<String> = (0..2).map(|_| key_package(who, mls)).collect();
    let body = json!({"key_packages": kps, "last_resort": key_package(who, mls)});
    let held = ok(&who.call(net, "e2ee.key_packages.publish", None, body));
    assert_eq!(held["held"], json!(2));
    assert_eq!(held["last_resort"], json!(true));
}

fn encrypted_channel(net: &mut Net, owner: &mut Client) -> ChannelId {
    let body = json!({"kind": {"t": "text"}, "name": "secret", "encrypted": true});
    let ch = ok(&owner.call(net, "channel.create", None, body));
    assert_eq!(ch["encrypted"], json!(true));
    assert_eq!(ch["history"], json!({"t": "since_joined"}));
    serde_json::from_value(ch["channel_id"].clone()).unwrap()
}

fn config() -> MlsGroupCreateConfig {
    MlsGroupCreateConfig::builder()
        .ciphersuite(CIPHERSUITE)
        .wire_format_policy(MIXED_PLAINTEXT_WIRE_FORMAT_POLICY)
        .use_ratchet_tree_extension(false)
        .build()
}

fn group_info(who: &Client, mls: &Mls) -> String {
    let g = mls.group.as_ref().unwrap();
    wire(
        &g.export_group_info(mls.provider.crypto(), &MemberSigner::new(&who.key), false)
            .unwrap(),
    )
}

fn create_group(net: &mut Net, who: &mut Client, mls: &mut Mls, ch: ChannelId) {
    let g = MlsGroup::new_with_group_id(
        &mls.provider,
        &MemberSigner::new(&who.key),
        &config(),
        group_id(ch),
        credential(who),
    )
    .unwrap();
    let tree = b64::encode(&g.export_ratchet_tree().tls_serialize_detached().unwrap());
    mls.group = Some(g);
    let body = json!({"group_info": group_info(who, mls), "tree": tree});
    let group = ok(&who.call(net, "e2ee.group.create", Some(ch), body));
    assert_eq!(group["epoch"], json!(0));
}

fn roster(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    ok(&who.call(net, "e2ee.roster.get", Some(ch), json!({})))
}

/// Commits the additions the roster lists; returns the response.
fn commit_adds(net: &mut Net, who: &mut Client, mls: &mut Mls, ch: ChannelId) -> Value {
    let r = roster(net, who, ch);
    let kps: Vec<KeyPackage> = r["add"]
        .as_array()
        .unwrap()
        .iter()
        .take(3)
        .map(|d| {
            KeyPackageIn::tls_deserialize_exact(bytes(&d["key_package"]))
                .unwrap()
                .validate(mls.provider.crypto(), ProtocolVersion::Mls10)
                .unwrap()
        })
        .collect();
    let signer = MemberSigner::new(&who.key);
    let g = mls.group.as_mut().unwrap();
    let epoch = g.epoch().as_u64();
    let (commit, welcome, _) = g
        .add_members_without_update(&mls.provider, &signer, &kps)
        .unwrap();
    g.merge_pending_commit(&mls.provider).unwrap();
    let body = json!({"epoch": epoch, "commit": wire(&commit), "group_info": group_info(who, mls),
        "welcome": wire(&welcome)});
    who.call(net, "e2ee.commit", Some(ch), body)
}

/// Joins from the member's `e2ee.welcome` and the tree the host serves.
fn join(net: &mut Net, who: &mut Client, mls: &mut Mls, ch: ChannelId) {
    who.pull(net);
    let welcomes = who.events_of("e2ee.welcome");
    let w = welcomes.last().expect("a welcome");
    assert_eq!(w["body"]["channel_id"], json!(ch));
    let mut tree = Vec::new();
    loop {
        let page = ok(&who.call(
            net,
            "e2ee.group.get",
            Some(ch),
            json!({"tree_offset": tree.len(), "epoch": w["body"]["epoch"]}),
        ));
        tree.extend(bytes(&page["tree"]));
        if tree.len() >= page["tree_len"].as_u64().unwrap() as usize {
            break;
        }
    }
    let MlsMessageBodyIn::Welcome(welcome) =
        MlsMessageIn::tls_deserialize_exact(bytes(&w["body"]["welcome"]))
            .unwrap()
            .extract()
    else {
        panic!("not a welcome")
    };
    let join = MlsGroupJoinConfig::builder()
        .wire_format_policy(MIXED_PLAINTEXT_WIRE_FORMAT_POLICY)
        .build();
    let tree = RatchetTreeIn::tls_deserialize_exact(&tree).unwrap();
    let g = StagedWelcome::new_from_welcome(&mls.provider, &join, welcome, Some(tree))
        .unwrap()
        .into_group(&mls.provider)
        .unwrap();
    mls.group = Some(g);
    who.events.clear();
}

fn seal(who: &Client, mls: &mut Mls, text: &str) -> String {
    let g = mls.group.as_mut().unwrap();
    let body = SealedBody::text(text).encode();
    wire(
        &g.create_message(&mls.provider, &MemberSigner::new(&who.key), &body)
            .unwrap(),
    )
}

fn send(net: &mut Net, who: &mut Client, ch: ChannelId, sealed: &str) -> Value {
    who.call(
        net,
        "message.send",
        Some(ch),
        json!({"content": "", "sealed": sealed}),
    )
}

/// Applies `e2ee.committed` events and opens `message.created` ones, in stream order.
fn read(net: &mut Net, who: &mut Client, mls: &mut Mls) -> Vec<Result<String, String>> {
    who.pull(net);
    let mut out = Vec::new();
    let events: Vec<Value> = std::mem::take(&mut who.events);
    for e in events {
        let kind = e["type"].as_str().unwrap_or_default();
        let Some(g) = mls.group.as_mut() else {
            continue;
        };
        let data = match kind {
            "e2ee.committed" => bytes(&e["body"]["commit"]),
            "message.created" if e["body"]["sealed"].is_string() => bytes(&e["body"]["sealed"]),
            _ => continue,
        };
        let msg = MlsMessageIn::tls_deserialize_exact(&data).unwrap();
        let Ok(proto) = msg.try_into_protocol_message() else {
            continue;
        };
        if proto.epoch() < g.epoch() && kind == "e2ee.committed" {
            continue;
        }
        match g.process_message(&mls.provider, proto) {
            Ok(p) => match p.into_content() {
                ProcessedMessageContent::ApplicationMessage(a) => {
                    let body = SealedBody::decode(&a.into_bytes()).unwrap();
                    out.push(Ok(body.content));
                }
                ProcessedMessageContent::StagedCommitMessage(c) => {
                    g.merge_staged_commit(&mls.provider, *c).unwrap();
                }
                _ => {}
            },
            Err(e) => out.push(Err(format!("{e:?}"))),
        }
    }
    out
}

fn db_contains(net: &Net, needle: &str) -> bool {
    let mut found = false;
    for entry in std::fs::read_dir(net.path.parent().unwrap()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file()
            && let Ok(data) = std::fs::read(&path)
        {
            found |= data.windows(needle.len()).any(|w| w == needle.as_bytes());
        }
    }
    found
}

#[test]
fn members_talk_in_an_encrypted_channel_the_host_cannot_read() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "E2ee", 2);
    let (mut a, mut b, mut c) = (Mls::new(), Mls::new(), Mls::new());
    let ch = encrypted_channel(&mut net, &mut f.owner);
    publish(&mut net, &mut f.members[0], &b);
    publish(&mut net, &mut f.members[1], &c);

    // No group yet: the roster says so, and nothing can be sealed.
    assert_eq!(
        roster(&mut net, &mut f.owner, ch)["has_group"],
        json!(false)
    );
    create_group(&mut net, &mut f.owner, &mut a, ch);
    // A second group for the same channel is refused.
    let again = f.members[0].call(
        &mut net,
        "e2ee.group.create",
        Some(ch),
        json!({"group_info": group_info(&f.owner, &a), "tree": "AQID"}),
    );
    assert_eq!(code(&again), "CONFLICT");

    // The owner learns who is due (live) and adds both members.
    f.owner.pull(&mut net);
    let due = f.owner.events_of("e2ee.roster_due");
    assert_eq!(
        due.last().unwrap()["body"]["add"].as_array().unwrap().len(),
        2
    );
    f.owner.events.clear();
    let committed = ok(&commit_adds(&mut net, &mut f.owner, &mut a, ch));
    assert_eq!(committed["epoch"], json!(1));
    join(&mut net, &mut f.members[0], &mut b, ch);
    join(&mut net, &mut f.members[1], &mut c, ch);
    let members = roster(&mut net, &mut f.owner, ch)["members"].clone();
    assert_eq!(members.as_array().unwrap().len(), 3);

    // A sealed message reaches both members; the host stores ciphertext only.
    let sealed = seal(&f.owner, &mut a, CANARY);
    let sent = ok(&send(&mut net, &mut f.owner, ch, &sealed));
    assert!(sent["message_id"].is_string());
    assert_eq!(
        read(&mut net, &mut f.members[0], &mut b),
        vec![Ok(CANARY.to_owned())]
    );
    assert_eq!(
        read(&mut net, &mut f.members[1], &mut c),
        vec![Ok(CANARY.to_owned())]
    );
    let reply = seal(&f.members[0], &mut b, "and back");
    ok(&send(&mut net, &mut f.members[0], ch, &reply));
    assert_eq!(
        read(&mut net, &mut f.owner, &mut a),
        vec![Ok("and back".to_owned())]
    );
    let history =
        ok(&f.members[1].call(&mut net, "message.history", Some(ch), json!({"limit": 10})));
    let first = &history["messages"].as_array().unwrap()[0];
    assert_eq!(first["content"], json!(""));
    assert!(first["sealed"].is_string());
    net.restart();
    assert!(
        !db_contains(&net, CANARY),
        "the canary reached the host's files"
    );
}

#[test]
fn the_host_refuses_what_an_encrypted_channel_does_not_allow() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Rules", 1);
    let (mut a, mut b) = (Mls::new(), Mls::new());
    let ch = encrypted_channel(&mut net, &mut f.owner);
    publish(&mut net, &mut f.members[0], &b);
    create_group(&mut net, &mut f.owner, &mut a, ch);

    // Plain text in an encrypted channel, and a sealed body in an ordinary one.
    let plain = f
        .owner
        .call(&mut net, "message.send", Some(ch), json!({"content": "hi"}));
    assert_eq!(code(&plain), "BAD_REQUEST");
    let sealed = seal(&f.owner, &mut a, "x");
    let general = f.general;
    assert_eq!(
        code(&send(&mut net, &mut f.owner, general, &sealed)),
        "BAD_REQUEST"
    );
    // A key package signed by another key than the member's is refused.
    let forged = key_package(&f.owner, &a);
    let body = json!({"key_packages": [forged]});
    let refused = f.members[0].call(&mut net, "e2ee.key_packages.publish", None, body);
    assert_eq!(code(&refused), "BAD_REQUEST");
    // A history change is refused: an encrypted channel's history is fixed.
    let upd = f.owner.call(
        &mut net,
        "channel.update",
        Some(ch),
        json!({"history": {"t": "full"}}),
    );
    assert_eq!(code(&upd), "BAD_REQUEST");

    ok(&commit_adds(&mut net, &mut f.owner, &mut a, ch));
    join(&mut net, &mut f.members[0], &mut b, ch);
    // A message of the old epoch is stale.
    assert_eq!(
        code(&send(&mut net, &mut f.owner, ch, &sealed)),
        "EPOCH_STALE"
    );
    // A commit made in an old epoch is stale.
    let signer = MemberSigner::new(&f.members[0].key);
    let g = b.group.as_mut().unwrap();
    let (upd, _, _) = g
        .self_update(&b.provider, &signer, LeafNodeParameters::default())
        .unwrap()
        .into_contents();
    let body = json!({"epoch": 0, "commit": wire(&upd), "group_info": group_info(&f.owner, &a)});
    assert_eq!(
        code(&f.members[0].call(&mut net, "e2ee.commit", Some(ch), body)),
        "EPOCH_STALE"
    );
    // In the current epoch, a self-update is neither an addition nor a removal.
    let body = json!({"epoch": 1, "commit": wire(&upd), "group_info": group_info(&f.owner, &a)});
    assert_eq!(
        code(&f.members[0].call(&mut net, "e2ee.commit", Some(ch), body)),
        "BAD_REQUEST"
    );
}

#[test]
fn a_banned_member_is_removed_before_anything_new_is_sealed() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Ban", 2);
    let (mut a, mut b, mut c) = (Mls::new(), Mls::new(), Mls::new());
    let ch = encrypted_channel(&mut net, &mut f.owner);
    publish(&mut net, &mut f.members[0], &b);
    publish(&mut net, &mut f.members[1], &c);
    create_group(&mut net, &mut f.owner, &mut a, ch);
    ok(&commit_adds(&mut net, &mut f.owner, &mut a, ch));
    join(&mut net, &mut f.members[0], &mut b, ch);
    join(&mut net, &mut f.members[1], &mut c, ch);

    let banned = id(&f.members[1]);
    ok(&f.owner.call(
        &mut net,
        "member.ban",
        None,
        json!({"member_id": banned, "delete_messages_s": 0}),
    ));
    let r = roster(&mut net, &mut f.owner, ch);
    assert_eq!(r["remove"], json!([banned]));
    // Nothing new is sealed while the banned member still holds the keys.
    let early = seal(&f.owner, &mut a, "too early");
    assert_eq!(
        code(&send(&mut net, &mut f.owner, ch, &early)),
        "COMMIT_REQUIRED"
    );

    // Member 0 commits the removal (with an update path); the owner applies it.
    let leaf = c.group.as_ref().unwrap().own_leaf_index();
    let signer = MemberSigner::new(&f.members[0].key);
    let g = b.group.as_mut().unwrap();
    let epoch = g.epoch().as_u64();
    let (remove, _, _) = g.remove_members(&b.provider, &signer, &[leaf]).unwrap();
    g.merge_pending_commit(&b.provider).unwrap();
    let info = wire(
        &g.export_group_info(b.provider.crypto(), &signer, false)
            .unwrap(),
    );
    let body = json!({"epoch": epoch, "commit": wire(&remove), "group_info": info});
    ok(&f.members[0].call(&mut net, "e2ee.commit", Some(ch), body));
    read(&mut net, &mut f.owner, &mut a);
    assert_eq!(
        roster(&mut net, &mut f.owner, ch)["members"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let now = seal(&f.owner, &mut a, "after the ban");
    ok(&send(&mut net, &mut f.owner, ch, &now));
    assert_eq!(
        read(&mut net, &mut f.members[0], &mut b),
        vec![Ok("after the ban".to_owned())]
    );
    // The banned member's old state cannot open it.
    let msg = MlsMessageIn::tls_deserialize_exact(b64::decode(&now).unwrap()).unwrap();
    let g = c.group.as_mut().unwrap();
    assert!(
        g.process_message(&c.provider, msg.try_into_protocol_message().unwrap())
            .is_err()
    );
}
