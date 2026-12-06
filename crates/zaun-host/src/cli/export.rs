//! `zaun-host export`: one community to a new bundle file, for another host.

use std::path::Path;

use zaun_community_protocol::ids::CommunityId;

use super::store::{engine, passphrase};
use crate::bundle::{DEFAULT_COSTS, Sealer};
use crate::cli::say::say;
use crate::config::FileConfig;
use crate::error::HostError;
use crate::files::Store;

/// `zaun-host export`: writes community `community` to the new bundle file `out`.
pub(super) fn export(
    config: &FileConfig,
    community: &str,
    out: &Path,
    passphrase_file: &Path,
) -> Result<(), HostError> {
    let c = CommunityId::from_b64(community)
        .map_err(|_| HostError::Invalid("--community is not a community id"))?;
    let pass = passphrase(passphrase_file)?;
    let (_lock, mut engine) = engine(config)?;
    let mut store = Store::new(&config.layout().simplex_dir());
    let mut sealer = Sealer::create(out, &pass, DEFAULT_COSTS)?;
    let result = engine.export_community(c, &mut store, &mut sealer);
    drop(sealer);
    let summary = match result {
        Ok(s) => s,
        Err(e) => {
            let _ = std::fs::remove_file(out);
            return Err(e.into());
        }
    };
    say!("exported community {}", c.to_b64());
    say!(
        "  {} members, {} messages, {} attachment files ({} missing on disk, left out)",
        summary.members,
        summary.messages,
        summary.attachments,
        summary.missing_files
    );
    say!(
        "  {} chunks, {} bytes, to {}",
        summary.chunks,
        summary.bytes,
        out.display()
    );
    say!(
        "  manifest hash {} (the owner approves it with the root key; the importer needs that approval)",
        zaun_community_protocol::b64::encode(&summary.manifest_hash)
    );
    Ok(())
}
