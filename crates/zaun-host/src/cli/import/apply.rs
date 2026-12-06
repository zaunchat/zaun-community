//! The import itself: the owner's files read, the bundle opened and loaded.

use std::path::Path;

use serde::Deserialize;
use zaun_community_engine::export::Authority;
use zaun_community_protocol::json::SignedJson;

use super::preview::print_preview;
use crate::bundle::Opener;
use crate::cli::store::{engine, passphrase};
use crate::files::Store;
use crate::prelude::*;

/// Longest `--descriptor` file, in bytes (a descriptor and a delegation fit in `max_frame`).
const DESCRIPTOR_FILE_MAX: usize = 1 << 20;

/// Reads a JSON file of at most [`DESCRIPTOR_FILE_MAX`] bytes; `what` names it in errors.
fn json_file<T: serde::de::DeserializeOwned>(
    path: &Path,
    what: &'static str,
) -> Result<T, HostError> {
    let io = |source| HostError::Io {
        path: path.to_owned(),
        source,
    };
    let text = std::fs::read(path).map_err(io)?;
    if text.len() > DESCRIPTOR_FILE_MAX {
        return Err(HostError::Invalid(what));
    }
    serde_json::from_slice(&text).map_err(|_| HostError::Invalid(what))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DescriptorFile {
    descriptor: SignedJson,
    delegation: SignedJson,
}

/// `zaun-host import`: loads the bundle `bundle`, with the owner's newer pair from
/// `descriptor` when the bundle does not carry the one naming this host, and the owner's
/// export approval from `approval` (required unless `dry_run`).
pub(in crate::cli) fn import(
    config: &FileConfig,
    bundle: &Path,
    passphrase_file: &Path,
    descriptor: Option<&Path>,
    approval: Option<&Path>,
    dry_run: bool,
) -> Result<(), HostError> {
    let authority = match descriptor {
        Some(path) => {
            let d: DescriptorFile = json_file(
                path,
                "--descriptor must be {\"descriptor\": …, \"delegation\": …} (≤ 1 MiB)",
            )?;
            Some(Authority {
                descriptor: d.descriptor,
                delegation: d.delegation,
            })
        }
        None => None,
    };
    let approval: Option<SignedJson> = match approval {
        Some(path) => Some(json_file(
            path,
            "--approval must be {\"bytes\": …, \"sig\": …} (≤ 1 MiB)",
        )?),
        None => None,
    };
    let pass = passphrase(passphrase_file)?;
    let mut opener = Opener::open(bundle, &pass)?;
    let (_lock, mut engine) = engine(config)?;
    if dry_run {
        let preview = engine.preview_import(&mut opener, authority.as_ref(), approval.as_ref())?;
        print_preview(&preview);
        if approval.is_none() {
            say!("  export approval: not given, not checked (the import requires --approval)");
        }
        return Ok(());
    }
    let approval = approval.ok_or(HostError::Invalid("import needs --approval"))?;
    let mut store = Store::new(&config.layout().simplex_dir());
    let summary =
        engine.import_community(&mut opener, &mut store, authority.as_ref(), &approval)?;
    // Streams this host numbered before mean nothing to the imported community's members,
    // and the other way round: every client resyncs (§6.3).
    engine.regenerate_incarnation()?;
    say!(
        "imported community {} (descriptor revision {}, delegation epoch {})",
        summary.community_id.to_b64(),
        summary.revision,
        summary.epoch
    );
    say!(
        "  {} members, {} messages, {} attachment files",
        summary.members,
        summary.messages,
        summary.attachments
    );
    if summary.bots_disabled > 0 {
        say!(
            "  {} hosted bots will not start when enabled: their package did not verify \
             again or install_policy does not let it in",
            summary.bots_disabled
        );
    }
    say!("  imported bots carry no registry source; it comes back with their next registry update");
    say!("  members reconnect to this host's address by their member keys");
    Ok(())
}
