//! Moving a community between two hosts (ADR-0013, migration.md): the owner delegates to the
//! new host on the old one, the old host exports, the new host imports, and members bind to
//! their old member ids by member key (`migration.reauth`).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::relay_common;
use crate::support;

use std::collections::HashMap;
use std::io::{self, Read};

use admin_common::{Root, raw, role, set};
use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, invite, ok};
use zaun_community_engine::AttachmentLimits;
use zaun_community_engine::export::{
    Authority, FileSink, FileSource, ImportError, ImportSummary, Record, RecordSink, RecordSource,
};
use zaun_community_engine::service::AdoptError;
use zaun_community_engine::transport::{Control, FileRef, Inbound};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::client::member::{ReauthTarget, reauth_body};
use zaun_community_protocol::client::owner::{self, delegate, next_revision, publish_body};
use zaun_community_protocol::command::attachment::caption;
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::ids::{AttachmentId, ChannelId, CommunityId, MemberId, RoleId};
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::signed::{ExportManifest, SignedObject};

const PHOTO: &[u8] = b"the bytes of a photo that moves with its community";

/// A host that stores attachments and takes relay-only ones on [`relay_common::SERVER`].
fn host() -> Net {
    Net::with_config(relay_common::config(AttachmentLimits::default()))
}

/// Bundle records kept in memory, read back as a source.
#[derive(Default, Clone)]
struct Bundle {
    records: Vec<Record>,
    at: usize,
}

impl RecordSink for Bundle {
    fn chunk(&mut self, record: &[u8]) -> io::Result<()> {
        self.records.push(Record::Chunk(record.to_vec()));
        Ok(())
    }
    fn manifest(&mut self, record: &[u8]) -> io::Result<()> {
        self.records.push(Record::Manifest(record.to_vec()));
        Ok(())
    }
}

impl RecordSource for Bundle {
    fn rewind(&mut self) -> io::Result<()> {
        self.at = 0;
        Ok(())
    }
    fn next_record(&mut self) -> io::Result<Option<Record>> {
        let r = self.records.get(self.at).cloned();
        self.at += 1;
        Ok(r)
    }
}

impl Bundle {
    fn bytes(&self) -> Vec<u8> {
        self.records
            .iter()
            .flat_map(|r| match r {
                Record::Chunk(b) | Record::Manifest(b) => b.clone(),
            })
            .collect()
    }
}

/// Attachment bytes by file, both as the old host's source and the new host's sink.
#[derive(Default)]
struct Disk {
    files: HashMap<FileRef, Vec<u8>>,
    staged: Vec<(FileRef, Vec<u8>)>,
    discarded: bool,
}

impl FileSource for Disk {
    fn size(&mut self, file: FileRef) -> io::Result<Option<u64>> {
        Ok(self.files.get(&file).map(|b| b.len() as u64))
    }
    fn open(&mut self, file: FileRef) -> io::Result<Box<dyn Read + '_>> {
        let bytes = self.files.get(&file).ok_or(io::ErrorKind::NotFound)?;
        Ok(Box::new(bytes.as_slice()))
    }
}

impl FileSink for Disk {
    fn create(&mut self, file: FileRef) -> io::Result<()> {
        self.staged.push((file, Vec::new()));
        Ok(())
    }
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.staged.last_mut().unwrap().1.extend_from_slice(data);
        Ok(())
    }
    fn commit(&mut self) -> io::Result<()> {
        self.files.extend(self.staged.drain(..));
        Ok(())
    }
    fn discard(&mut self) {
        self.staged.clear();
        self.discarded = true;
    }
}

/// The old host with a community worth moving, and what was put in it.
struct Before {
    old: Net,
    f: Fixture,
    root: Root,
    disk: Disk,
    invite_secret: Vec<u8>,
    moderator_role: RoleId,
    banned: MemberId,
    photo: AttachmentId,
    message_count: usize,
}

fn secret_bytes(b64: &str) -> Vec<u8> {
    zaun_community_protocol::b64::decode(b64).unwrap()
}

fn upload_photo(net: &mut Net, who: &mut Client, ch: ChannelId, disk: &mut Disk) -> AttachmentId {
    let body = ok(&who.call(
        net,
        "attachment.upload",
        Some(ch),
        json!({"name": "photo.jpg", "size": PHOTO.len(), "mime": "image/jpeg",
            "sha3_256": zaun_community_protocol::b64::encode(&content_hash(PHOTO)), "keep": true}),
    ));
    let id: AttachmentId = serde_json::from_value(body["attachment_id"].clone()).unwrap();
    net.feed(Inbound::FileOffered {
        from: who.tref.clone(),
        offer: "offer".into(),
        caption: caption(id),
        size: PHOTO.len() as u64,
    });
    let file = FileRef {
        community: who.community.unwrap(),
        attachment: id,
    };
    net.feed(Inbound::FileReceived {
        file,
        size: PHOTO.len() as u64,
        sha3_256: content_hash(PHOTO),
    });
    disk.files.insert(file, PHOTO.to_vec());
    net.transport.controls.clear();
    who.pull(net);
    id
}

fn before() -> Before {
    let mut old = host();
    let mut f = community(&mut old, "Moving", 3);
    // Member 1 is an enabled external bot; it must arrive disabled (audit A8).
    {
        let db = rusqlite::Connection::open(&old.path).unwrap();
        let c = f.genesis.community_id;
        let m = f.members[1].member.unwrap();
        let bot = zaun_community_protocol::ids::BotId::random().unwrap();
        db.execute(
            "UPDATE members SET bot_id = ?3 WHERE community_id = ?1 AND member_id = ?2",
            rusqlite::params![c.as_bytes(), m.as_bytes(), bot.as_bytes()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO bots (community_id, bot_id, member_id, kind, app_id, name, version, \
             signed, grants, state, installed_at, updated_at, granted_at) VALUES \
             (?1, ?2, ?3, 'external', 'org.example.moved', 'Moved', '', 0, \
             '{\"permissions\":\"0\",\"capabilities\":{\"dms\":true}}', 'enabled', 0, 0, 0)",
            rusqlite::params![c.as_bytes(), bot.as_bytes(), m.as_bytes()],
        )
        .unwrap();
    }
    let root = Root::of(&f.genesis);
    let mut disk = Disk::default();
    let ch = f.general;
    let invite_secret = secret_bytes(&invite(&mut old, &mut f.owner));
    // A role for member 0, and a channel override for it.
    let r = ok(&f
        .owner
        .call(&mut old, "role.create", None, json!({"name": "moderators"})));
    let moderator_role: RoleId = serde_json::from_value(r["role_id"].clone()).unwrap();
    let m0 = f.members[0].member.unwrap();
    ok(&f.owner.call(
        &mut old,
        "member.roles.update",
        None,
        json!({"member_id": m0, "add": [moderator_role], "remove": []}),
    ));
    ok(&f.owner.call(
        &mut old,
        "channel.permissions.update",
        Some(ch),
        set(json!([role(
            moderator_role,
            P::MANAGE_MESSAGES,
            P::empty()
        )])),
    ));
    // A stricter admission policy.
    ok(&f.owner.call(
        &mut old,
        "admission.policy.update",
        None,
        json!({"level": {"t": "high"}}),
    ));
    // Messages, one with a photo.
    for text in ["first", "second"] {
        ok(&f
            .owner
            .call(&mut old, "message.send", Some(ch), json!({"content": text})));
    }
    let photo = upload_photo(&mut old, &mut f.owner, ch, &mut disk);
    ok(&f.owner.call(
        &mut old,
        "message.send",
        Some(ch),
        json!({"content": "a photo", "attachments": [photo]}),
    ));
    // Member 2 is banned.
    let banned = f.members[2].member.unwrap();
    ok(&f.owner.call(
        &mut old,
        "member.ban",
        None,
        json!({"member_id": banned, "delete_messages_s": 0}),
    ));
    Before {
        old,
        f,
        root,
        disk,
        invite_secret,
        moderator_role,
        banned,
        photo,
        message_count: 3,
    }
}

/// The owner's delegation of the community to `to`, epoch 2, and the revision embedding it.
fn hand_off(b: &Before, to: &Net) -> Authority {
    let c = b.f.genesis.community_id;
    let now = b.old.clock_now();
    let info = owner::HostInfo::new(
        to.host_public_key(),
        vec!["simplex:/contact#/?v=2&smp=new-host".to_owned()],
    );
    let g = delegate(&b.root.key, c, &info, 2, None, now).unwrap();
    let (signed, _) = publish_body(
        next_revision(&b.root.current, now),
        &b.root.key,
        Some(&g),
        None,
    )
    .unwrap();
    Authority {
        descriptor: signed.to_json(),
        delegation: g.to_json(),
    }
}

fn publish(b: &mut Before, a: &Authority) {
    let resp = b.f.owner.call(
        &mut b.old,
        "community.descriptor.publish",
        None,
        json!({ "descriptor": a.descriptor, "delegation": a.delegation }),
    );
    ok(&resp);
}

fn export(b: &mut Before) -> Bundle {
    let mut bundle = Bundle::default();
    let c = b.f.genesis.community_id;
    let summary = b
        .old
        .engine
        .export_community(c, &mut b.disk, &mut bundle)
        .unwrap();
    assert_eq!(summary.members, 4);
    assert_eq!(summary.messages, b.message_count as u64);
    assert_eq!(summary.attachments, 1);
    assert_eq!(summary.missing_files, 0);
    bundle
}

impl Bundle {
    /// `SHA3-256` of the manifest's canonical bytes (what `zaun-host export` prints), or
    /// zeros when the bundle has none.
    fn manifest_hash(&self) -> [u8; 32] {
        let Some(Record::Manifest(record)) = self.records.last() else {
            return [0; 32];
        };
        let len = u32::from_be_bytes(record[..4].try_into().unwrap()) as usize;
        record.get(4..4 + len).map_or([0; 32], content_hash)
    }
}

/// The owner's export approval of `bundle`, signed by `root` (§4.10).
fn approval_by(root: &SecretKey, c: CommunityId, bundle: &Bundle) -> SignedJson {
    owner::approve_export(root, c, bundle.manifest_hash(), 0)
        .unwrap()
        .to_json()
}

/// Imports `bundle` into `new` with the owner's approval of it (the root key in force).
fn import(
    new: &mut Net,
    b: &Before,
    bundle: &mut Bundle,
    disk: &mut Disk,
    authority: Option<&Authority>,
) -> Result<ImportSummary, ImportError> {
    let approval = approval_by(&b.root.key, b.f.genesis.community_id, bundle);
    new.engine
        .import_community(bundle, disk, authority, &approval)
}

/// §4.10: a bundle signed by a host the root delegated to is not enough; the root key in
/// force must approve this very bundle.
#[test]
fn an_import_without_a_valid_root_approval_is_refused() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let bundle = export(&mut b);
    let mut other = bundle.clone();
    resign_manifest(&mut other, &b.old.host_key(), |m| m.exported_at += 1);
    let host_key = b.old.host_key();
    let stranger = SecretKey::generate().unwrap();
    let refusals = [
        // Signed by the old host's key, which signed the manifest.
        approval_by(&host_key, c, &bundle),
        // Signed by some other key.
        approval_by(&stranger, c, &bundle),
        // The root's approval of another bundle of the same community.
        approval_by(&b.root.key, c, &other),
        // The root's approval naming another community.
        approval_by(&b.root.key, CommunityId::from_bytes([3; 32]), &bundle),
        // Not a signed object at all.
        SignedJson {
            bytes: vec![1],
            sig: vec![1],
        },
    ];
    for approval in refusals {
        let mut source = bundle.clone();
        let mut disk = Disk::default();
        let err = new
            .engine
            .import_community(&mut source, &mut disk, None, &approval)
            .unwrap_err();
        assert!(matches!(err, ImportError::Approval), "{err}");
        assert!(disk.files.is_empty());
    }
    // The preview without an approval runs; with a bad one it is refused too.
    let mut source = bundle.clone();
    new.engine.preview_import(&mut source, None, None).unwrap();
    let mut source = bundle.clone();
    let bad = approval_by(&stranger, c, &bundle);
    let err = new.engine.preview_import(&mut source, None, Some(&bad));
    assert!(matches!(err, Err(ImportError::Approval)));
    let mut source = bundle;
    import(&mut new, &b, &mut source, &mut Disk::default(), None).unwrap();
}

/// A connection to `net` that proves `key` for `c` with `migration.reauth`.
fn reauth(
    net: &mut Net,
    name: &str,
    key: &SecretKey,
    c: CommunityId,
    epoch: u64,
) -> (Client, Value) {
    let mut client = Client::new(name);
    client.key = SecretKey::from_bytes(key.expose_secret());
    net.feed(Inbound::Opened(client.tref.clone()));
    let welcome = client.hello(net, Some(c));
    assert!(
        welcome["descriptor"].is_object(),
        "the new host offers the community"
    );
    let target = ReauthTarget {
        community_id: c,
        host_id: client.host_id.unwrap(),
        delegation_epoch: epoch,
        host_challenge: client.challenge.unwrap(),
    };
    let b = reauth_body(&client.key, target, net.clock_now()).unwrap();
    let resp = client.call_with(
        net,
        "migration.reauth",
        zaun_community_protocol::ids::RequestId::random().unwrap(),
        Some(c),
        None,
        &serde_json::to_value(&b).unwrap(),
    );
    if resp["ok"] == true {
        client.community = Some(c);
        client.member = Some(serde_json::from_value(resp["body"]["member_id"].clone()).unwrap());
    }
    (client, resp)
}

#[test]
fn a_community_moves_with_its_bans_policy_roles_messages_and_files() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    // The old host no longer operates the community.
    let refused = b.f.members[0].call(
        &mut b.old,
        "message.send",
        Some(b.f.general),
        json!({"content": "x"}),
    );
    assert_eq!(code(&refused), "HOST_NOT_AUTHORIZED");
    let bundle = export(&mut b);
    // Invitation secrets never leave the old host; only their hashes do.
    let all = bundle.bytes();
    assert!(
        !all.windows(b.invite_secret.len())
            .any(|w| w == b.invite_secret)
    );

    let mut disk = Disk::default();
    let mut source = bundle.clone();
    let summary = import(&mut new, &b, &mut source, &mut disk, None).unwrap();
    assert_eq!((summary.revision, summary.epoch), (2, 2));
    assert_eq!(summary.members, 4);
    assert_eq!(summary.attachments, 1);
    let photo = FileRef {
        community: c,
        attachment: b.photo,
    };
    assert_eq!(disk.files.get(&photo).map(Vec::as_slice), Some(PHOTO));
    // Bots arrive disabled: the old host's grants are not this operator's choice.
    let states: Vec<String> = raw(&new)
        .prepare("SELECT state FROM bots")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(states, ["disabled"]);

    // Members bind to their old member ids by their member keys.
    let (mut owner, resp) = reauth(&mut new, "owner-new", &b.f.owner.key, c, 2);
    assert_eq!(ok(&resp)["member_id"], json!(b.f.owner.member.unwrap()));
    let (mut m0, resp) = reauth(&mut new, "m0-new", &b.f.members[0].key, c, 2);
    let m0_id = b.f.members[0].member.unwrap();
    assert_eq!(ok(&resp)["member_id"], json!(m0_id));
    // The banned key stays banned.
    let (_, resp) = reauth(&mut new, "m2-new", &b.f.members[2].key, c, 2);
    assert_eq!(code(&resp), "BANNED");
    // An unknown key is not a member.
    let stranger = SecretKey::generate().unwrap();
    let (_, resp) = reauth(&mut new, "stranger", &stranger, c, 2);
    assert_eq!(code(&resp), "NOT_FOUND");
    // A second connection for a bound member is refused.
    let (_, resp) = reauth(&mut new, "m0-again", &b.f.members[0].key, c, 2);
    assert_eq!(code(&resp), "CONFLICT");

    // History, roles and the role's channel override came along.
    let history = ok(&m0.call(
        &mut new,
        "message.history",
        Some(b.f.general),
        json!({"limit": 50}),
    ));
    let texts: Vec<&str> = history["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    for t in ["first", "second", "a photo"] {
        assert!(texts.contains(&t), "{t} in {texts:?}");
    }
    // The search index is not in the bundle: the new host's triggers indexed what it imported.
    let found = ok(&m0.call(
        &mut new,
        "message.search",
        None,
        json!({"content": "photo"}),
    ));
    assert_eq!(found["hits"][0]["message"]["content"], "a photo", "{found}");
    let me = ok(&m0.call(&mut new, "member.get", None, json!({"member_id": m0_id})));
    assert!(
        me["role_ids"]
            .as_array()
            .unwrap()
            .contains(&json!(b.moderator_role)),
        "{me}"
    );
    let overrides: i64 = raw(&new)
        .query_row(
            "SELECT count(*) FROM permission_overwrites WHERE community_id = ?1 AND target_id = ?2",
            rusqlite::params![c.as_bytes(), b.moderator_role.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(overrides, 1);
    // The admission policy is the stricter one.
    let policy = ok(&owner.call(&mut new, "admission.policy.get", None, json!({})));
    assert_eq!(policy["policy"]["requires_approval"], true, "{policy}");
    // The ban record is keyed by the banned member's key hash.
    let bans = ok(&owner.call(&mut new, "member.bans", None, json!({"limit": 10})));
    assert_eq!(bans["bans"].as_array().unwrap().len(), 1, "{bans}");
    assert_eq!(bans["bans"][0]["display_name"], "member 2", "{bans}");
    let banned_key: i64 = raw(&new)
        .query_row(
            "SELECT count(*) FROM bans b JOIN members m ON m.community_id = b.community_id \
             AND m.member_id = b.member_id AND m.member_key_hash = b.member_key_hash \
             WHERE b.community_id = ?1 AND b.member_id = ?2",
            rusqlite::params![c.as_bytes(), b.banned.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(banned_key, 1);
    // The photo can be downloaded from the new host.
    ok(&m0.call(
        &mut new,
        "attachment.download",
        Some(b.f.general),
        json!({"attachment_id": b.photo}),
    ));
    assert!(
        new.transport
            .controls
            .iter()
            .any(|c| matches!(c, Control::SendFile { file, .. } if *file == photo))
    );
    // The community is operated: the owner posts again and is still the owner; member 0 is
    // still on probation, as it was on the old host.
    ok(&owner.call(
        &mut new,
        "message.send",
        Some(b.f.general),
        json!({"content": "hello again"}),
    ));
    ok(&owner.call(
        &mut new,
        "community.update",
        None,
        json!({"default_slowmode_s": 2}),
    ));
    let held = m0.call(
        &mut new,
        "message.send",
        Some(b.f.general),
        json!({"content": "hi"}),
    );
    assert_eq!(code(&held), "FORBIDDEN");
    assert_eq!(held["error"]["reason"], "probation");

    // A second import of the same community is refused.
    let mut again = bundle;
    let err = import(&mut new, &b, &mut again, &mut Disk::default(), None).unwrap_err();
    assert!(matches!(err, ImportError::Exists), "{err}");
}

#[test]
fn a_bundle_taken_before_the_hand_off_imports_with_the_owners_new_pair() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    let mut new = host();
    // Exported while the old host still operated the community: its own delegation names it.
    let bundle = export(&mut b);
    let mut source = bundle.clone();
    let err = import(&mut new, &b, &mut source, &mut Disk::default(), None).unwrap_err();
    assert!(
        matches!(err, ImportError::Adopt(AdoptError::NotDelegatedHere)),
        "{err}"
    );
    let authority = hand_off(&b, &new);
    let mut source = bundle;
    let summary = import(
        &mut new,
        &b,
        &mut source,
        &mut Disk::default(),
        Some(&authority),
    )
    .unwrap();
    assert_eq!((summary.revision, summary.epoch), (2, 2));
    let (_, resp) = reauth(&mut new, "m1-new", &b.f.members[1].key, c, 2);
    assert_eq!(
        ok(&resp)["member_id"],
        json!(b.f.members[1].member.unwrap())
    );
    // A proof made for the old epoch is refused.
    let (_, resp) = reauth(&mut new, "m0-old-epoch", &b.f.members[0].key, c, 1);
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
}

#[test]
fn a_host_the_owner_did_not_name_cannot_import() {
    let mut b = before();
    let new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let bundle = export(&mut b);
    let mut third = host();
    let mut source = bundle;
    let mut disk = Disk::default();
    let err = import(&mut third, &b, &mut source, &mut disk, None).unwrap_err();
    assert!(
        matches!(err, ImportError::Adopt(AdoptError::NotDelegatedHere)),
        "{err}"
    );
    assert!(disk.discarded && disk.files.is_empty());
    // The owner's pair for the new host does not help a third host either.
    let mut source = export(&mut b);
    let err = import(
        &mut third,
        &b,
        &mut source,
        &mut Disk::default(),
        Some(&authority),
    )
    .unwrap_err();
    assert!(matches!(err, ImportError::Adopt(_)), "{err}");
}

#[test]
fn any_change_to_a_chunk_or_the_manifest_is_refused_and_nothing_is_written() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let bundle = export(&mut b);
    let n = bundle.records.len();
    let cases: Vec<(&str, Bundle)> = vec![
        ("a flipped chunk byte", {
            let mut t = bundle.clone();
            if let Record::Chunk(bytes) = &mut t.records[3] {
                let mid = bytes.len() / 2;
                bytes[mid] ^= 1;
            }
            t
        }),
        ("a flipped manifest byte", {
            let mut t = bundle.clone();
            if let Record::Manifest(bytes) = &mut t.records[n - 1] {
                bytes[40] ^= 1;
            }
            t
        }),
        ("a dropped chunk", {
            let mut t = bundle.clone();
            t.records.remove(1);
            t
        }),
        ("two chunks swapped", {
            let mut t = bundle.clone();
            t.records.swap(1, 2);
            t
        }),
        ("no manifest", {
            let mut t = bundle.clone();
            t.records.pop();
            t
        }),
        ("a record after the manifest", {
            let mut t = bundle.clone();
            t.records.push(Record::Chunk(vec![1, 2, 3]));
            t
        }),
    ];
    for (what, mut t) in cases {
        let mut disk = Disk::default();
        let err = import(&mut new, &b, &mut t, &mut disk, None);
        assert!(err.is_err(), "{what} was accepted");
        assert!(disk.files.is_empty(), "{what}: files left behind");
        let rows: i64 = raw(&new)
            .query_row(
                "SELECT count(*) FROM communities WHERE community_id = ?1",
                [c.as_bytes()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0, "{what}: rows written");
    }
    // The same chunks under a manifest re-signed by a key no delegation names.
    let mut rogue = bundle.clone();
    let Some(Record::Manifest(record)) = rogue.records.pop() else {
        panic!("no manifest")
    };
    let len = u32::from_be_bytes(record[..4].try_into().unwrap()) as usize;
    let mut m = ExportManifest::decode_unverified(&record[4..4 + len]).unwrap();
    let key = SecretKey::generate().unwrap();
    m.host_public_key = key.public_key();
    let signed = m.sign(&key).unwrap();
    let mut resigned = Vec::new();
    for part in [signed.bytes(), signed.signature().as_bytes()] {
        resigned.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
        resigned.extend_from_slice(part);
    }
    rogue.records.push(Record::Manifest(resigned));
    let err = import(&mut new, &b, &mut rogue, &mut Disk::default(), None).unwrap_err();
    assert!(
        matches!(err, ImportError::Adopt(AdoptError::ExporterNotDelegated)),
        "{err}"
    );
    let mut fine = bundle;
    import(&mut new, &b, &mut fine, &mut Disk::default(), None).unwrap();
}

#[test]
fn a_descriptor_update_tells_a_member_where_the_community_went() {
    use zaun_community_protocol::event::DescriptorUpdated;
    use zaun_community_protocol::signed::{AcceptedState, validate_pair};
    let mut b = before();
    let c = b.f.genesis.community_id;
    let new = host();
    let authority = hand_off(&b, &new);
    // What a member stored when it joined: the genesis pair.
    let genesis = validate_pair(
        &c,
        &b.f.genesis.descriptor,
        &b.f.genesis.delegation,
        &[],
        None,
        b.old.clock_now(),
    )
    .unwrap();
    let accepted: AcceptedState = genesis.state().clone();
    let old_host = genesis.delegation().object().host_id;
    publish(&mut b, &authority);
    b.f.members[0].pull(&mut b.old);
    let event = b.f.members[0]
        .events_of("community.descriptor_updated")
        .pop()
        .unwrap();
    let update: DescriptorUpdated = serde_json::from_value(event["body"].clone()).unwrap();
    let moved = zaun_community_protocol::client::member::moved(
        &c,
        &update,
        &[],
        &accepted,
        old_host,
        b.old.clock_now(),
    )
    .unwrap()
    .expect("a move");
    assert_eq!(moved.host_public_key, new.host_public_key());
    assert_eq!(moved.delegation_epoch, 2);
    assert_eq!(
        moved.host_addresses,
        ["simplex:/contact#/?v=2&smp=new-host"]
    );
    // Once the client stored the move, the genesis pair (epoch 1) is a rollback.
    let back = DescriptorUpdated {
        descriptor: b.f.genesis.descriptor.clone(),
        delegation: b.f.genesis.delegation.clone(),
    };
    let err = zaun_community_protocol::client::member::moved(
        &c,
        &back,
        &[],
        moved.pair.state(),
        moved.host_id,
        b.old.clock_now(),
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            zaun_community_protocol::signed::ValidityError::RevisionRollback
                | zaun_community_protocol::signed::ValidityError::EpochRollback
        ),
        "{err:?}"
    );
}

/// A suspension (a descriptor without a delegation) keeps the epoch floor: a takeover pair
/// whose delegation has an older epoch than the one the bundle's host held is a rollback
/// (§4.3 rule 5).
#[test]
fn a_suspended_bundle_keeps_its_delegation_epoch_floor() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    // Epoch 2, still on the old host; then suspended.
    let again = hand_off(&b, &b.old);
    publish(&mut b, &again);
    b.root.current = zaun_community_protocol::signed::CommunityDescriptor::decode_unverified(
        &again.descriptor.bytes,
    )
    .unwrap();
    let now = b.old.clock_now();
    let mut suspended = next_revision(&b.root.current, now);
    suspended.delegation = None;
    let (signed, body) = publish_body(suspended, &b.root.key, None, None).unwrap();
    ok(&b.f.owner.call(
        &mut b.old,
        "community.descriptor.publish",
        None,
        serde_json::to_value(&body).unwrap(),
    ));
    b.root.accept(&signed);
    let mut bundle = export(&mut b);
    // The owner's pair for the new host, at epoch 1.
    let mut new = host();
    let info = owner::HostInfo::new(
        new.host_public_key(),
        vec!["simplex:/contact#/?v=2&smp=new-host".to_owned()],
    );
    let g = delegate(&b.root.key, c, &info, 1, None, now).unwrap();
    let (d, _) = publish_body(
        next_revision(&b.root.current, now),
        &b.root.key,
        Some(&g),
        None,
    )
    .unwrap();
    let older = Authority {
        descriptor: d.to_json(),
        delegation: g.to_json(),
    };
    let err = import(
        &mut new,
        &b,
        &mut bundle,
        &mut Disk::default(),
        Some(&older),
    )
    .unwrap_err();
    assert!(
        matches!(err, ImportError::Adopt(AdoptError::Invalid(_))),
        "{err}"
    );
}

/// Replaces the bundle's manifest with `edit` of it, signed by `key`.
fn resign_manifest(bundle: &mut Bundle, key: &SecretKey, edit: impl FnOnce(&mut ExportManifest)) {
    let Some(Record::Manifest(record)) = bundle.records.pop() else {
        panic!("no manifest")
    };
    let len = u32::from_be_bytes(record[..4].try_into().unwrap()) as usize;
    let mut m = ExportManifest::decode_unverified(&record[4..4 + len]).unwrap();
    edit(&mut m);
    let signed = m.sign(key).unwrap();
    let mut resigned = Vec::new();
    for part in [signed.bytes(), signed.signature().as_bytes()] {
        resigned.extend_from_slice(&u32::try_from(part.len()).unwrap().to_be_bytes());
        resigned.extend_from_slice(part);
    }
    bundle.records.push(Record::Manifest(resigned));
}

/// The manifest's revision and epoch are those of the community row the bundle carries.
#[test]
fn a_manifest_naming_another_revision_or_epoch_is_refused() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let bundle = export(&mut b);
    let exporter = b.old.host_key();
    let edits: [fn(&mut ExportManifest); 2] = [|m| m.revision += 1, |m| m.delegation_epoch -= 1];
    for edit in edits {
        let mut forged = bundle.clone();
        resign_manifest(&mut forged, &exporter, edit);
        let err = import(&mut new, &b, &mut forged, &mut Disk::default(), None).unwrap_err();
        assert!(matches!(err, ImportError::Format(_)), "{err}");
    }
    let rows: i64 = raw(&new)
        .query_row(
            "SELECT count(*) FROM communities WHERE community_id = ?1",
            [c.as_bytes()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
}

/// After a takeover, a stored descriptor that does not decode is a corrupt row:
/// `migration.reauth` answers `INTERNAL`, never falls back to suite 1 (§3.3).
#[test]
fn reauth_against_a_corrupt_stored_descriptor_is_internal() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let mut bundle = export(&mut b);
    import(&mut new, &b, &mut bundle, &mut Disk::default(), None).unwrap();
    raw(&new)
        .execute(
            "UPDATE communities SET descriptor = x'01' WHERE community_id = ?1",
            [c.as_bytes()],
        )
        .unwrap();
    let key = SecretKey::from_bytes(b.f.members[0].key.expose_secret());
    let (_, resp) = reauth(&mut new, "member 0", &key, c, 2);
    assert_eq!(code(&resp), "INTERNAL");
}

#[test]
fn an_import_never_keeps_a_registry_source_from_the_bundle() {
    let mut b = before();
    let c = b.f.genesis.community_id;
    // The bundle claims the official registry for a bot: its owner signed it, no registry did.
    let db = rusqlite::Connection::open(&b.old.path).unwrap();
    db.execute(
        "INSERT INTO bots (community_id, bot_id, member_id, kind, app_id, name, version, signed, \
         grants, state, installed_at, updated_at, granted_at, source_kind, source_registry_id, \
         source_registry_name) VALUES (?1, ?2, ?3, 'external', 'org.example.forged', 'Forged', \
         '', 0, '{\"permissions\":\"0\",\"capabilities\":{}}', 'enabled', 0, 0, 0, 'official', \
         ?4, 'official')",
        rusqlite::params![
            c.as_bytes(),
            [3u8; 16].as_slice(),
            b.f.members[0].member.unwrap().as_bytes(),
            [9u8; 32].as_slice()
        ],
    )
    .unwrap();
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let mut source = export(&mut b);
    import(&mut new, &b, &mut source, &mut Disk::default(), None).unwrap();
    let db = rusqlite::Connection::open(&new.path).unwrap();
    let kind: Option<String> = db
        .query_row("SELECT source_kind FROM bots", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kind, None, "the mark does not move with the bundle");
}

/// A bundle carries a kept file's bytes, and a relay-only file as its description with its
/// end, which keeps working on the new host until it expires; one whose server the new host
/// does not list arrives expired, and an expired one as a record only.
#[test]
fn a_bundle_carries_kept_bytes_and_relay_files_as_descriptions() {
    use relay_common::{SERVER, description, post, upload};
    let mut b = before();
    let c = b.f.genesis.community_id;
    let ch = b.f.general;
    let here = description(SERVER, 600);
    let relay = |net: &mut Net, who: &mut Client, d: &str| -> AttachmentId {
        let body = ok(&upload(net, who, ch, PHOTO, d));
        serde_json::from_value(body["attachment_id"].clone()).unwrap()
    };
    let moving = relay(&mut b.old, &mut b.f.owner, &here);
    // The old host also lists another server, which the new host does not.
    b.old
        .config
        .file_servers
        .push("xftp://b.example.org".into());
    b.old.restart();
    b.f.owner.hello(&mut b.old, Some(c));
    let elsewhere = relay(
        &mut b.old,
        &mut b.f.owner,
        &description("xftp://b.example.org", 600),
    );
    post(&mut b.old, &mut b.f.owner, ch, &[moving, elsewhere]);
    b.message_count += 1;
    let mut new = host();
    let authority = hand_off(&b, &new);
    publish(&mut b, &authority);
    let bundle = export(&mut b);
    let mut disk = Disk::default();
    let summary = import(&mut new, &b, &mut bundle.clone(), &mut disk, None).unwrap();
    assert_eq!(summary.attachments, 1, "only the kept photo's bytes");
    let state = |a: AttachmentId| relay_common::column(&new, a, "state");
    use rusqlite::types::Value as Sql;
    assert_eq!(state(b.photo), Sql::Text("stored".into()));
    assert_eq!(state(moving), Sql::Text("relay".into()));
    assert_eq!(state(elsewhere), Sql::Text("expired".into()));
    assert_eq!(
        relay_common::column(&new, moving, "relay_sender"),
        Sql::Null,
        "sealed again"
    );
    // The new host sends it from the member's upload, under the same description and end.
    let ends = relay_common::column(&b.old, moving, "expires_at");
    assert_eq!(relay_common::column(&new, moving, "expires_at"), ends);
    let (mut owner, resp) = reauth(&mut new, "owner-new", &b.f.owner.key, c, 2);
    ok(&resp);
    ok(&owner.call(
        &mut new,
        "attachment.download",
        Some(ch),
        json!({"attachment_id": moving}),
    ));
    let sent = new.transport.controls.iter().find_map(|ctl| match ctl {
        Control::SendFile {
            file,
            relay: Some(r),
            ..
        } if file.attachment == moving => Some(r.sender.to_string()),
        _ => None,
    });
    assert_eq!(sent.as_deref(), Some(here.as_str()));
}
