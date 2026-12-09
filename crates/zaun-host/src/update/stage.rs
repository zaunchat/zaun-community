//! Download, verify and try a release before anything is replaced (ADR-0021 §1, §4.1–4.2).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::UpdateError;
use super::manifest::{MAX_TARBALL, Manifest};
use super::source::{Fetch, MANIFEST, Release, SIGNATURE};
use super::state::{self, Paths};
use super::tarball;
use super::trust::{self, ReleaseKey};
use super::version::Version;
use crate::layout::Layout;

/// The binary's name in `staged/`.
const BINARY: &str = "zaun-host";

/// A release in `update/staged/`, verified.
#[derive(Debug, Clone)]
pub struct Staged {
    /// Its manifest.
    pub manifest: Manifest,
    /// The new binary (mode 0755).
    pub binary: PathBuf,
}

impl Staged {
    /// The version it brings.
    #[must_use]
    pub const fn version(&self) -> Version {
        self.manifest.version
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks the tarball against the manifest's size and SHA-256 for `arch`, and takes the
/// binary out of it.
fn checked_binary(m: &Manifest, arch: &str, tarball: &[u8]) -> Result<Vec<u8>, UpdateError> {
    let a = m
        .artifact(arch)
        .ok_or_else(|| UpdateError::Manifest(format!("no build for {arch}")))?;
    if tarball.len() as u64 != a.size {
        return Err(UpdateError::Digest(format!(
            "{} is {} bytes; the manifest says {}",
            a.file,
            tarball.len(),
            a.size
        )));
    }
    let digest = hex(&Sha256::digest(tarball));
    if digest != a.sha256 {
        return Err(UpdateError::Digest(format!(
            "{} has SHA-256 {digest}; the manifest says {}",
            a.file, a.sha256
        )));
    }
    tarball::binary(tarball)
}

/// Downloads `release`'s tarball for `arch` into `update/staged/` (replacing what was
/// there), checks it and unpacks the binary.
///
/// # Errors
/// [`UpdateError`] for a failed download or check; `staged/` is then removed.
pub fn download(
    release: &Release,
    fetch: &dyn Fetch,
    layout: &Layout,
    arch: &str,
) -> Result<Staged, UpdateError> {
    let paths = Paths::new(layout);
    let dir = paths.staged();
    state::remove_dir(&dir)?;
    let result = (|| {
        state::private_dir(&dir)?;
        let a = release
            .manifest
            .artifact(arch)
            .ok_or_else(|| UpdateError::Manifest(format!("no build for {arch}")))?;
        let url = release.url(&a.file);
        let tarball = fetch
            .get(&url, MAX_TARBALL)?
            .ok_or_else(|| UpdateError::NotFound(url.clone()))?;
        let binary = checked_binary(&release.manifest, arch, &tarball)?;
        state::write_bytes(&dir.join(&a.file), &tarball, 0o600)?;
        state::write_bytes(&dir.join(SIGNATURE), &release.signature, 0o600)?;
        state::write_bytes(&dir.join(BINARY), &binary, 0o755)?;
        // Last: its presence means the folder is complete.
        state::write_bytes(&dir.join(MANIFEST), &release.manifest_bytes, 0o600)?;
        Ok(Staged {
            manifest: release.manifest.clone(),
            binary: dir.join(BINARY),
        })
    })();
    if result.is_err() {
        let _ = state::remove_dir(&dir);
    }
    result
}

/// What `update/staged/` holds, verified again from its files (signature, tarball digest, and
/// the binary equal to the tarball's); `None` when nothing is staged.
///
/// # Errors
/// [`UpdateError`] when what is staged does not verify.
pub fn load(
    layout: &Layout,
    keys: &[ReleaseKey],
    arch: &str,
) -> Result<Option<Staged>, UpdateError> {
    let dir = Paths::new(layout).staged();
    let read = |p: &Path| std::fs::read(p).map_err(|e| UpdateError::io(p, e));
    let manifest_path = dir.join(MANIFEST);
    if !manifest_path.is_file() {
        return Ok(None);
    }
    let bytes = read(&manifest_path)?;
    trust::verify(&bytes, &read(&dir.join(SIGNATURE))?, keys)?;
    let manifest = Manifest::parse(&bytes)?;
    let a = manifest
        .artifact(arch)
        .ok_or_else(|| UpdateError::Manifest(format!("no build for {arch}")))?;
    let binary = checked_binary(&manifest, arch, &read(&dir.join(&a.file))?)?;
    let path = dir.join(BINARY);
    if read(&path)? != binary {
        return Err(UpdateError::Digest(
            "the staged binary is not the one in the tarball".into(),
        ));
    }
    Ok(Some(Staged {
        manifest,
        binary: path,
    }))
}

/// Runs `cmd`, waits at most `limit`, returns its standard output; an error for a non-zero
/// exit, a timeout (the child is killed) or a failure to start.
fn run_for(mut cmd: Command, limit: Duration, what: &str) -> Result<String, UpdateError> {
    let fail = |why: String| UpdateError::Preflight(format!("{what}: {why}"));
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| fail(format!("does not start: {e}")))?;
    let step = Duration::from_millis(50);
    let mut waited = Duration::ZERO;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if waited >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail(format!("no answer within {} s", limit.as_secs())));
            }
            Ok(None) => {
                std::thread::sleep(step);
                waited += step;
            }
            Err(e) => return Err(fail(e.to_string())),
        }
    };
    let mut out = String::new();
    let mut err = String::new();
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_string(&mut out);
    }
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    if status.success() {
        Ok(out)
    } else {
        let last = err.lines().last().unwrap_or("").trim().to_owned();
        Err(fail(format!("{status}: {last}")))
    }
}

/// Tries the staged binary with nothing replaced: it must say its version, then load
/// `config_path` and migrate a fresh copy of `host.db` (`update preflight`). `in_use`: a host
/// is serving on this data directory.
///
/// # Errors
/// [`UpdateError::Preflight`] with what failed.
pub fn preflight(
    staged: &Staged,
    layout: &Layout,
    config_path: &Path,
    in_use: bool,
) -> Result<(), UpdateError> {
    let mut version = Command::new(&staged.binary);
    version.arg("version");
    let said = run_for(version, Duration::from_secs(30), "the new binary")?;
    let expected = format!("zaun-host {}", staged.version());
    if said.trim() != expected {
        return Err(UpdateError::Preflight(format!(
            "the new binary says {:?}, the release is {}",
            said.trim(),
            staged.version()
        )));
    }
    let dir = Paths::new(layout).staged().join("preflight");
    state::remove_dir(&dir)?;
    let result = (|| {
        let db = dir.join("host.db");
        state::private_dir(&dir)?;
        if layout.host_db().is_file() {
            crate::cli::backup::host_db(layout, &db, in_use)
                .map_err(|e| UpdateError::Preflight(format!("copying host.db: {e}")))?;
        }
        let mut try_it = Command::new(&staged.binary);
        try_it
            .args(["update", "preflight", "--config"])
            .arg(config_path)
            .arg("--db")
            .arg(&db);
        run_for(
            try_it,
            Duration::from_secs(600),
            "the new binary's preflight",
        )
        .map(|_| ())
    })();
    let _ = state::remove_dir(&dir);
    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::update::manifest::tests::manifest_json;
    use crate::update::source::tests::MapFetch;
    use crate::update::trust::tests::{sign, test_key};

    fn release(tarball: &[u8], size: Option<u64>) -> (Release, MapFetch, Vec<ReleaseKey>) {
        let (s, k) = test_key(3);
        let m = manifest_json("0.9.0", "stable", "")
            .replace(
                "\"size\":10",
                &format!("\"size\":{}", size.unwrap_or(tarball.len() as u64)),
            )
            .replace(&"ab".repeat(32), &hex(&Sha256::digest(tarball)));
        let sig = sign(&s, m.as_bytes());
        let release = Release {
            manifest: Manifest::parse(m.as_bytes()).unwrap(),
            manifest_bytes: m.into_bytes(),
            signature: sig,
            key_id: "test",
            base: "https://r.example/".into(),
        };
        let mut f = MapFetch::default();
        f.files.insert(
            "https://r.example/zaun-host-v0.9.0-x86_64-linux-musl.tar.gz".into(),
            tarball.to_vec(),
        );
        (release, f, vec![k])
    }

    #[test]
    fn a_good_tarball_is_staged_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let gz = tarball::pack(&[("d/zaun-host", b"#!/bin/sh\n")]);
        let (r, f, keys) = release(&gz, None);
        let staged = download(&r, &f, &layout, "x86_64").unwrap();
        assert_eq!(std::fs::read(&staged.binary).unwrap(), b"#!/bin/sh\n");
        let again = load(&layout, &keys, "x86_64").unwrap().unwrap();
        assert_eq!(again.version(), staged.version());
        std::fs::write(&staged.binary, b"swapped").unwrap();
        assert!(load(&layout, &keys, "x86_64").is_err(), "a changed binary");
    }

    #[test]
    fn a_wrong_size_or_digest_stages_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::new(dir.path());
        let gz = tarball::pack(&[("d/zaun-host", b"bin")]);
        let (r, f, _) = release(&gz, Some(gz.len() as u64 + 1));
        assert!(matches!(
            download(&r, &f, &layout, "x86_64"),
            Err(UpdateError::Digest(_))
        ));
        let (r, mut f, keys) = release(&gz, None);
        let mut evil = gz.clone();
        let last = evil.len() - 1;
        evil[last] ^= 1;
        f.files
            .insert(r.url("zaun-host-v0.9.0-x86_64-linux-musl.tar.gz"), evil);
        assert!(matches!(
            download(&r, &f, &layout, "x86_64"),
            Err(UpdateError::Digest(_))
        ));
        assert!(!Paths::new(&layout).staged().exists());
        assert!(load(&layout, &keys, "x86_64").unwrap().is_none());
    }
}
