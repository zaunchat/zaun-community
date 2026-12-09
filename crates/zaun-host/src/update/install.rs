//! Whether this install may replace its own binary (ADR-0021 §4.3, §6), and the commands an
//! operator runs when it may not.

use std::path::{Path, PathBuf};

use super::manifest::Manifest;
use super::source::Release;

/// The container image releases are published as.
pub const IMAGE: &str = "ghcr.io/zaunchat/zaun-host";

/// Where the running binary is, and whether the host may replace it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// It may: the binary's path.
    Replaceable(PathBuf),
    /// In a container: the image is updated, not the binary.
    Container,
    /// It may not: why (the binary's path, when known, is in the message).
    Fixed(String),
}

/// Whether the process runs in a container: `/.dockerenv` (Docker), `/run/.containerenv`
/// (Podman) or `container=` in the environment (systemd-nspawn, LXC, Podman).
#[must_use]
pub fn in_container() -> bool {
    Path::new("/.dockerenv").exists()
        || Path::new("/run/.containerenv").exists()
        || std::env::var_os("container").is_some_and(|v| !v.is_empty())
}

/// What `exe` (this process's binary, read at start) allows.
#[must_use]
pub fn target(exe: Option<&Path>, container: bool) -> Target {
    if container {
        return Target::Container;
    }
    let Some(exe) = exe else {
        return Target::Fixed("the path of this binary is unknown".into());
    };
    let shown = exe.display();
    match std::fs::symlink_metadata(exe) {
        Ok(m) if m.file_type().is_file() => {}
        Ok(_) => return Target::Fixed(format!("{shown} is a link, not the binary itself")),
        Err(e) => return Target::Fixed(format!("{shown}: {e}")),
    }
    if exe.starts_with("/nix/store") {
        return Target::Fixed(format!("{shown} is in the Nix store: update it with Nix"));
    }
    let Some(dir) = exe.parent() else {
        return Target::Fixed(format!("{shown} has no folder"));
    };
    match rustix::fs::access(dir, rustix::fs::Access::WRITE_OK) {
        Ok(()) => Target::Replaceable(exe.to_owned()),
        Err(rustix::io::Errno::ROFS) => Target::Fixed(format!(
            "{} is read-only for this host (systemd's ProtectSystem, or a read-only mount)",
            dir.display()
        )),
        Err(_) => Target::Fixed(format!(
            "this host's user may not write {} (it belongs to another user)",
            dir.display()
        )),
    }
}

/// How to take `release` by hand, for `target`.
#[must_use]
pub fn manual_steps(release: &Release, target: &Target, arch: &str) -> String {
    let m: &Manifest = &release.manifest;
    if *target == Target::Container {
        let minor = format!("{}.{}", m.version.major, m.version.minor);
        return format!(
            "  docker pull {IMAGE}:{v}   (or :{minor}, or :latest for stable)\n  \
             then recreate the container (docker compose up -d), or let Watchtower do it.",
            v = m.version
        );
    }
    let Some(a) = m.artifact(arch) else {
        return format!("  there is no {arch} build of {}", m.version);
    };
    let exe = match target {
        Target::Replaceable(p) => p.display().to_string(),
        _ => "/usr/local/bin/zaun-host".to_owned(),
    };
    let dir = a.file.strip_suffix(".tar.gz").unwrap_or(&a.file);
    format!(
        "  curl -fLO {url}\n  \
         echo '{sha}  {file}' | sha256sum -c\n  \
         tar -xzf {file}\n  \
         zaun-host backup /var/backups/zaun-host-{from}   (with your --config or --data-dir)\n  \
         sudo install -m 0755 {dir}/zaun-host {exe}\n  \
         sudo systemctl restart zaun-host",
        url = release.url(&a.file),
        sha = a.sha256,
        file = a.file,
        from = super::version::Version::current(),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_binary_in_a_writable_folder_is_replaceable_and_others_are_not() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("zaun-host");
        std::fs::write(&exe, b"bin").unwrap();
        assert_eq!(target(Some(&exe), false), Target::Replaceable(exe.clone()));
        assert_eq!(target(Some(&exe), true), Target::Container);
        assert!(matches!(target(None, false), Target::Fixed(_)));
        assert!(matches!(
            target(Some(&dir.path().join("gone")), false),
            Target::Fixed(_)
        ));
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&exe, &link).unwrap();
        assert!(matches!(target(Some(&link), false), Target::Fixed(_)));
        if rustix::process::geteuid().as_raw() != 0 {
            use std::os::unix::fs::PermissionsExt;
            let ro = dir.path().join("ro");
            std::fs::create_dir(&ro).unwrap();
            let bin = ro.join("zaun-host");
            std::fs::write(&bin, b"bin").unwrap();
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o500)).unwrap();
            assert!(matches!(target(Some(&bin), false), Target::Fixed(_)));
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
}
