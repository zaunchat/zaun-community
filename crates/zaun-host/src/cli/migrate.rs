//! `export` and `import`: moving a community to another host (ADR-0013, `hosting.md`
//! "Moving a community"). Both take the store lock, so they refuse while `run` is serving,
//! and the bundle file is encrypted with a passphrase read from a mode-0600 file.

use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;
use zaun_community_engine::clock::SystemClock;
use zaun_community_engine::export::{Authority, ImportPreview};
use zaun_community_engine::{Engine, EngineConfig, HostKeys};
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::json::SignedJson;
use zeroize::Zeroizing;

use crate::bundle::{DEFAULT_COSTS, Opener, Sealer};
use crate::config::FileConfig;
use crate::error::HostError;
use crate::files::Store;
use crate::keyfile;
use crate::lock::StoreLock;
use crate::{private_file, secret_file};

/// Longest bundle passphrase file, in bytes.
const PASSPHRASE_FILE_MAX: usize = 1024;
/// Longest `--descriptor` file, in bytes (a descriptor and a delegation fit in `max_frame`).
const DESCRIPTOR_FILE_MAX: usize = 1 << 20;

/// The bundle passphrase: the file's bytes without one trailing newline.
fn passphrase(path: &Path) -> Result<Zeroizing<Vec<u8>>, HostError> {
    let mut bytes = private_file::read(path, PASSPHRASE_FILE_MAX)?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    Ok(bytes)
}

/// The store lock (so `run` is not serving) and the engine on `host.db`, as this host: its
/// key files are where `[keys]` says (`secret.key` is made when a host from before it has
/// none, as `run` would).
pub(super) fn engine(config: &FileConfig) -> Result<(StoreLock, Engine), HostError> {
    let layout = config.layout();
    let lock = StoreLock::acquire(&layout.simplex_dir())?;
    let keys = HostKeys {
        host: keyfile::load(&config.host_key_file)?,
        secret: secret_file::load_or_create(&config.secret_key_file)?,
    };
    let engine = Engine::open(
        &layout.host_db(),
        keys,
        EngineConfig::default(),
        Arc::new(SystemClock),
    )?;
    Ok((lock, engine))
}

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
pub(super) fn import(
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

/// `import --dry-run`: what the bundle would bring in. Prints ids, names and grants; never
/// message content or secrets.
fn print_preview(p: &ImportPreview) {
    let s = &p.summary;
    say!("dry run: the bundle verifies; nothing was imported");
    say!(
        "community {} (descriptor revision {}, delegation epoch {})",
        s.community_id.to_b64(),
        s.revision,
        s.epoch
    );
    say!(
        "  {} members, {} messages, {} attachment files",
        s.members,
        s.messages,
        s.attachments
    );
    say!("  who can run it:");
    for a in &p.admins {
        let role = if a.owner { "owner" } else { "ADMINISTRATOR" };
        let name = a.nickname.as_deref().unwrap_or("-");
        say!("    {} {name:?} ({role})", a.member_id.to_b64());
    }
    if p.everyone_admin {
        say!("    WARNING: @everyone holds ADMINISTRATOR: every member can run it");
    }
    if p.bots.is_empty() {
        say!("  bots: none");
    }
    for b in &p.bots {
        say!(
            "  bot {} {} {:?} ({}, {}, {})",
            b.app_id,
            b.version,
            b.name,
            b.bot_id.to_b64(),
            b.state,
            if b.signed { "signed" } else { "UNSIGNED" }
        );
        let names: Vec<&str> = b.permissions.iter_names().map(|(n, _)| n).collect();
        let names = if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        };
        say!("    permissions: {names}");
        say!("    grants: {}", b.grants);
    }
}
