//! `zaun-host purge` and `zaun-host compact` (schema.md "Deleting a community"). Both take the
//! store lock, so they refuse while `run` is serving.

use std::path::Path;

use zaun_community_engine::expression_store::ExpressionStore;
use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::ids::CommunityId;

use super::doctor::CHAT_DB;
use super::store::engine;
use crate::files::{EXPRESSIONS, FOLDER};
use crate::keys::passphrase::Passphrase;
use crate::prelude::*;
use crate::transport::SimplexTransport;

/// Removes `dir` and everything in it; absent is fine.
fn remove_tree(dir: &Path) -> Result<bool, HostError> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(HostError::Io {
            path: dir.to_owned(),
            source,
        }),
    }
}

/// `zaun-host purge --community ID --yes`: deletes the community's rows, its stored
/// attachment files and its bots' storage, then compacts `host.db`; its attachments' uploads
/// leave the SimpleX store.
pub(super) fn purge(config: &FileConfig, community: &str, yes: bool) -> Result<(), HostError> {
    let c = CommunityId::from_b64(community)
        .map_err(|_| HostError::Invalid("--community is not a community id"))?;
    if !yes {
        return Err(HostError::Invalid(
            "purge deletes the community, its history and files for good: add --yes",
        ));
    }
    let layout = config.layout();
    // Read first, when there is a SimpleX store: a purge that could not open it to forget the
    // community's uploads would delete nothing.
    let store_dir = layout.simplex_dir();
    let passphrase = if store_dir.join(CHAT_DB).exists() {
        let (p, _) = Passphrase::resolve(config)?;
        SimplexTransport::stored(&store_dir, &p)?;
        Some(p)
    } else {
        None
    };
    let (_lock, mut engine) = engine(config)?;
    let summary = engine.purge_community(c)?;
    // The SimpleX store still holds the uploads of its attachments: a relay-only file's
    // adopted sender description (its keys) and the host's own upload of a kept one.
    let files: Vec<FileRef> = summary
        .attachments
        .iter()
        .map(|a| FileRef {
            community: c,
            attachment: *a,
        })
        .collect();
    // And the uploads of its big stickers (§8.16), named by the images still on disk.
    let images: Vec<String> = crate::files::ExpressionFiles::new(&store_dir)
        .list(c)
        .unwrap_or_default()
        .iter()
        .map(|h| crate::files::image_upload_name(c, h))
        .collect();
    let uploads = match &passphrase {
        Some(p) => SimplexTransport::forget_stored(&store_dir, p, &files, &images)?,
        None => 0,
    };
    // The rows are gone; the files follow. A failure here leaves files no row names, which a
    // second purge cannot find, so it is reported with the paths to remove by hand.
    let files = layout.simplex_dir().join(FOLDER).join(c.to_b64());
    remove_tree(&files)?;
    // Its custom emoji and sticker images (§8.16).
    remove_tree(&layout.simplex_dir().join(EXPRESSIONS).join(c.to_b64()))?;
    for bot in &summary.bots {
        remove_tree(&layout.bots_dir().join(bot.to_b64()))?;
    }
    say!("purged community {}", c.to_b64());
    say!(
        "  {} rows, {} bot(s) with their storage, its attachment files and {} upload(s) in the SimpleX store",
        summary.rows,
        summary.bots.len(),
        uploads
    );
    if summary.compacted {
        say!("  host.db compacted, its WAL emptied");
    } else {
        say!("  WARNING: another process was reading host.db; run `zaun-host compact` next");
    }
    say!(
        "  copies members already received, and files on the XFTP servers until they expire, are not reachable from here"
    );
    Ok(())
}
