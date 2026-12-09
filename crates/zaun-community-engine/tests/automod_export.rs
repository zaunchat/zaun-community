//! AutoMod rules move with their community (specification §8.17, ADR-0013): an export
//! carries them; their revision counter stays with the host.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::automod_kit;
use crate::support;

use std::io::{self, Read};

use admin_common::{Root, raw};
use automod_kit::{keyword_rule, mod_channel};
use serde_json::json;
use support::{Net, community, ok};
use zaun_community_engine::export::{
    Authority, FileSink, FileSource, Record, RecordSink, RecordSource,
};
use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::client::owner::{self, delegate, next_revision, publish_body};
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

fn rules(net: &Net) -> Vec<(Vec<u8>, String, String, String)> {
    let conn = raw(net);
    let mut stmt = conn
        .prepare("SELECT rule_id, name, trigger, actions FROM automod_rules ORDER BY rule_id")
        .unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn an_export_carries_the_rules() {
    let mut old = Net::new();
    let mut f = community(&mut old, "Moving", 0);
    let c = f.genesis.community_id;
    let log = mod_channel(&mut old, &mut f.owner);
    keyword_rule(&mut old, &mut f.owner, &["spam*"], "no spam", Some(log));
    ok(&f.owner.call(
        &mut old,
        "automod.rules.create",
        None,
        json!({"name": "links", "enabled": false, "trigger": {"t": "links"}, "actions": [{"t": "block"}]}),
    ));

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
    let moved = rules(&new);
    assert_eq!(moved.len(), 2);
    assert_eq!(moved, rules(&old));
    let revisions: i64 = raw(&new)
        .query_row("SELECT count(*) FROM automod_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(revisions, 0, "the revision counter is host-local");
}
