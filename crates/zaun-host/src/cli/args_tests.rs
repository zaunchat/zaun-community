use std::path::PathBuf;

use super::args::{Command, ConfigSource, parse};

fn p(args: &[&str]) -> Result<Command, super::args::ArgError> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    parse(&owned)
}

#[test]
fn init_takes_a_data_dir_and_repeated_servers() {
    let c = p(&[
        "init",
        "--data-dir",
        "/d",
        "--smp",
        "smp://a@h",
        "--smp",
        "smp://b@h",
        "--xftp",
        "xftp://c@h",
    ])
    .unwrap();
    assert_eq!(
        c,
        Command::Init {
            data_dir: PathBuf::from("/d"),
            config: None,
            smp: vec!["smp://a@h".into(), "smp://b@h".into()],
            xftp: vec!["xftp://c@h".into()],
        }
    );
    let c = p(&[
        "init",
        "-d",
        "/d",
        "--smp",
        "smp://a@h",
        "--config",
        "/etc/z.toml",
    ])
    .unwrap();
    assert!(
        matches!(c, Command::Init { config: Some(ref f), .. } if f == &PathBuf::from("/etc/z.toml"))
    );
}

#[test]
fn init_needs_a_data_dir_and_takes_servers_optionally() {
    assert_eq!(
        p(&["init", "--data-dir", "/d"]).unwrap(),
        Command::Init {
            data_dir: PathBuf::from("/d"),
            config: None,
            smp: Vec::new(),
            xftp: Vec::new(),
        }
    );
    assert!(p(&["init", "--smp", "smp://a@h"]).is_err());
    assert!(p(&["init", "--data-dir", "/d", "--smp"]).is_err());
    assert!(p(&["init", "--data-dir", "--smp", "smp://a@h"]).is_err());
}

#[test]
fn the_other_commands_take_a_config_source() {
    assert_eq!(p(&["run"]).unwrap(), Command::Run(ConfigSource::Default));
    assert_eq!(
        p(&["serve", "--config", "/c.toml"]).unwrap(),
        Command::Run(ConfigSource::File("/c.toml".into()))
    );
    assert_eq!(
        p(&["address", "--data-dir", "/d"]).unwrap(),
        Command::Address(ConfigSource::DataDir("/d".into()))
    );
    assert_eq!(
        p(&["id", "-c", "/c"]).unwrap(),
        Command::Id(ConfigSource::File("/c".into()))
    );
    assert_eq!(
        p(&["status"]).unwrap(),
        Command::Status(ConfigSource::Default)
    );
    assert_eq!(
        p(&["doctor"]).unwrap(),
        Command::Doctor(ConfigSource::Default)
    );
    assert_eq!(
        p(&["doctor", "-d", "/d"]).unwrap(),
        Command::Doctor(ConfigSource::DataDir("/d".into()))
    );
}

#[test]
fn help_and_version() {
    for args in [&[][..], &["help"], &["-h"], &["--help"], &["run", "--help"]] {
        assert_eq!(p(args).unwrap(), Command::Help, "{args:?}");
    }
    assert_eq!(p(&["--version"]).unwrap(), Command::Version);
    assert_eq!(p(&["version"]).unwrap(), Command::Version);
}

#[test]
fn mistakes_are_refused() {
    assert!(p(&["start"]).is_err());
    assert!(
        p(&["run", "--smp", "smp://a@h"]).is_err(),
        "--smp is for init only"
    );
    assert!(p(&["run", "--config", "/a", "--data-dir", "/b"]).is_err());
    assert!(p(&["run", "--config", "/a", "--config", "/b"]).is_err());
    assert!(p(&["run", "--passphrase", "x"]).is_err());
    assert!(p(&["id", "extra"]).is_err());
    assert!(
        p(&["doctor", "--probe"]).is_err(),
        "doctor has no network probe"
    );
    assert!(p(&["doctor", "--smp", "smp://a@h"]).is_err());
}
