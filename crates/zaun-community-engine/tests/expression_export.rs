//! Custom emoji, sticker and avatar images move with their community (specification §8.16,
//! §8.3, ADR-0013): an export carries each image in its row, and an import checks and stores it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::expression_kit;
use crate::support;

use std::io::{self, Read};

use admin_common::{Root, raw};
use expression_kit::{avatar_upload, emoji, gif, hash, host, png, sticker};
use serde_json::json;
use support::{community, ok};
use zaun_community_engine::export::{
    Authority, FileSink, FileSource, Record, RecordSink, RecordSource,
};
use zaun_community_engine::expression_store::ExpressionStore;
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

fn count(net: &support::Net, table: &str) -> i64 {
    raw(net)
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn an_export_carries_each_image_and_the_import_stores_it() {
    let (mut old, old_store) = host();
    let mut f = community(&mut old, "Moving", 0);
    let c = f.genesis.community_id;
    // An animated avatar of nearly 1 MiB (§8.3) moves with its member, image and all.
    let face = gif(256, 4, 260_000);
    assert!(face.len() > 1_040_000 && face.len() <= 1 << 20);
    ok(&avatar_upload(&mut old, &mut f.owner, &face));
    ok(&f.owner.call(
        &mut old,
        "member.avatar.set",
        None,
        json!({"image": {"mime": "image/gif", "sha3_256": hash(&face), "width": 256,
            "height": 256, "animated": true}}),
    ));
    // 24 commands in a row: let the `commands` budget refill.
    old.advance(10_000);
    // `big` is over the inline limit: it moves like any other image.
    let (small, big) = (
        png(8, 8, 1),
        expression_kit::png_with(300, 300, &vec![2; 100_000], &[]),
    );
    ok(&emoji(&mut old, &mut f.owner, "wave", &small));
    let cat = ok(&sticker(&mut old, &mut f.owner, "cat", &big));
    ok(&f.owner.call(
        &mut old,
        "message.send",
        Some(f.general),
        json!({"content": "", "sticker_ids": [cat["expression_id"]]}),
    ));
    // One more image the old host lost: its row stays behind, counted as missing.
    let lost = png(8, 8, 3);
    ok(&emoji(&mut old, &mut f.owner, "lost", &lost));
    old_store.remove(c, &content_hash(&lost)).unwrap();

    let (mut new, new_store) = host();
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
    let summary = old
        .engine
        .export_community(c, &mut NoFiles, &mut bundle)
        .unwrap();
    assert_eq!(summary.missing_files, 1);
    let approval = owner::approve_export(&root.key, c, bundle.manifest_hash(), 0)
        .unwrap()
        .to_json();
    new.engine
        .import_community(&mut bundle, &mut NoFiles, None, &approval)
        .unwrap();
    assert!(new_store.has(c, &content_hash(&small)));
    assert!(new_store.has(c, &content_hash(&big)));
    assert!(!new_store.has(c, &content_hash(&lost)));
    assert_eq!(count(&new, "expressions"), 2);
    assert_eq!(count(&new, "message_stickers"), 1);
    assert!(new_store.has(c, &content_hash(&face)));
    assert_eq!(count(&new, "member_avatars"), 1);
}
