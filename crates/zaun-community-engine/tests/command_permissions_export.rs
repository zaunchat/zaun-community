//! Command permissions move with their community (specification §8.14 "Command
//! permissions", ADR-0013): an export carries the bot-wide and per-command lists, and the
//! importing host enforces them; bot logs stay behind.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use std::io::{self, Read};

use admin_common::{Root, raw};
use serde_json::{Value, json};
use support::{Net, community, mark_external_bot, ok};
use zaun_community_engine::export::{
    Authority, FileSink, FileSource, Record, RecordSink, RecordSource,
};
use zaun_community_engine::repo::bot_logs::NewEntry;
use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::client::owner::{self, delegate, next_revision, publish_body};
use zaun_community_protocol::command::bot::LogLevel;
use zaun_community_protocol::crypto::content_hash;

#[derive(Default)]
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
        self.at += 1;
        Ok(self.records.get(self.at - 1).cloned())
    }
}

impl Bundle {
    fn manifest_hash(&self) -> [u8; 32] {
        let Some(Record::Manifest(record)) = self.records.last() else {
            return [0; 32];
        };
        let len = u32::from_be_bytes(record[..4].try_into().unwrap()) as usize;
        content_hash(&record[4..4 + len])
    }
}

/// No attachments here: an empty folder both ways.
struct NoFiles;

impl FileSource for NoFiles {
    fn size(&mut self, _: FileRef) -> io::Result<Option<u64>> {
        Ok(None)
    }
    fn open(&mut self, _: FileRef) -> io::Result<Box<dyn Read + '_>> {
        Err(io::ErrorKind::NotFound.into())
    }
}

impl FileSink for NoFiles {
    fn create(&mut self, _: FileRef) -> io::Result<()> {
        Ok(())
    }
    fn write(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn commit(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn discard(&mut self) {}
}

/// `(command_id, overrides)` rows, bot-wide (`X''`) first.
fn rows(net: &Net) -> Vec<(Vec<u8>, String)> {
    raw(net)
        .prepare("SELECT command_id, overrides FROM command_permissions ORDER BY command_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn an_export_carries_command_permissions_and_not_bot_logs() {
    let mut old = Net::new();
    let mut f = community(&mut old, "Moving", 2);
    let c = f.genesis.community_id;
    let bot_id = mark_external_bot(&old, c, f.members[0].member.unwrap());
    let set = ok(&f.members[0].call(
        &mut old,
        "command.set",
        None,
        json!({"commands": [{"name": "ping", "description": "Ping"}]}),
    ));
    let ping = set["commands"][0]["command_id"].clone();
    let person = f.members[1].member.unwrap();
    for (command, overrides) in [
        (
            Value::Null,
            json!([{"kind": "channel", "id": "AAAAAAAAAAAAAAAAAAAAAA", "allow": false}]),
        ),
        (
            ping.clone(),
            json!([{"kind": "member", "id": person, "allow": false}]),
        ),
    ] {
        ok(&f.owner.call(
            &mut old,
            "command.permissions.update",
            None,
            json!({"bot_id": bot_id, "command_id": command, "overrides": overrides}),
        ));
    }
    old.engine.bot_logs(&[(
        bot_id,
        NewEntry {
            at: old.clock_now(),
            level: LogLevel::Info,
            kind: None,
            text: "operational".into(),
        },
    )]);
    let before = rows(&old);
    assert_eq!(before.len(), 2);
    assert!(before[0].0.is_empty());

    let mut new = Net::new();
    let root = Root::of(&f.genesis);
    let now = old.clock_now();
    let info = owner::HostInfo::new(
        new.host_public_key(),
        vec!["simplex:/contact#/?v=2&smp=new".into()],
    );
    let g = delegate(&root.key, c, &info, 2, None, now).unwrap();
    let (signed, _) =
        publish_body(next_revision(&root.current, now), &root.key, Some(&g), None).unwrap();
    let authority = Authority {
        descriptor: signed.to_json(),
        delegation: g.to_json(),
    };
    ok(&f.owner.call(
        &mut old,
        "community.descriptor.publish",
        None,
        json!({"descriptor": authority.descriptor, "delegation": authority.delegation}),
    ));
    let mut bundle = Bundle::default();
    old.engine
        .export_community(c, &mut NoFiles, &mut bundle)
        .unwrap();
    let approval = owner::approve_export(&root.key, c, bundle.manifest_hash(), 0)
        .unwrap()
        .to_json();
    new.engine
        .import_community(&mut bundle, &mut NoFiles, None, &approval)
        .unwrap();
    assert_eq!(rows(&new), before);
    let logs: i64 = raw(&new)
        .query_row("SELECT count(*) FROM bot_logs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(logs, 0);
}
