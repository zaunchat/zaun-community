use std::path::PathBuf;

use super::args::{Command, ConfigSource, parse};
use crate::control::BotRequest;

fn p(args: &[&str]) -> Result<Command, super::args::ArgError> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    parse(&owned)
}

fn request(args: &[&str]) -> BotRequest {
    match p(args).unwrap() {
        Command::Bot { request, .. } => request,
        other => panic!("{other:?}"),
    }
}

#[test]
fn install_takes_a_community_a_source_and_grants() {
    let c = p(&[
        "bot",
        "install",
        "--data-dir",
        "/d",
        "--community",
        "C",
        "--grant",
        "SEND_MESSAGES,message_content,network:api.example.org,storage:8",
        "--yes",
        "/srv/poll.zbot",
    ])
    .unwrap();
    assert_eq!(
        c,
        Command::Bot {
            source: ConfigSource::DataDir(PathBuf::from("/d")),
            request: BotRequest::Install {
                community: "C".into(),
                source: "/srv/poll.zbot".into(),
                grant: Some(vec![
                    "SEND_MESSAGES".into(),
                    "message_content".into(),
                    "network:api.example.org".into(),
                    "storage:8".into(),
                ]),
            },
            yes: true,
            follow: false,
            value_files: Vec::new(),
        }
    );
    let all = request(&[
        "bot",
        "install",
        "--community",
        "C",
        "--grant-all",
        "https://x.org/p.zbot",
    ]);
    assert!(matches!(all, BotRequest::Install { grant: None, .. }));
}

#[test]
fn yes_without_grants_grants_nothing_and_grant_all_grants_the_request() {
    let install = |extra: &[&str]| {
        let mut args = vec!["bot", "install", "--community", "C"];
        args.extend_from_slice(extra);
        args.push("/srv/poll.zbot");
        match request(&args) {
            BotRequest::Install { grant, .. } => grant,
            other => panic!("{other:?}"),
        }
    };
    // Unattended: nothing beyond what `bot grant` adds later.
    assert_eq!(install(&["--yes"]), Some(Vec::new()));
    // Asked first (no --yes): the operator agrees to what is shown, so all of it.
    assert_eq!(install(&[]), None);
    assert_eq!(install(&["--grant-all", "--yes"]), None);
    assert_eq!(
        install(&["--grant", "SEND_MESSAGES", "--yes"]),
        Some(vec!["SEND_MESSAGES".to_owned()])
    );
}

#[test]
fn every_subcommand_parses() {
    assert_eq!(
        request(&["bot", "list"]),
        BotRequest::List { community: None }
    );
    assert_eq!(
        request(&["bot", "info", "--community", "C", "b"]),
        BotRequest::Info {
            community: "C".into(),
            bot: "b".into()
        }
    );
    assert_eq!(
        request(&["bot", "update", "--community", "C", "--all"]),
        BotRequest::Update {
            community: "C".into(),
            bot: None,
            source: None
        }
    );
    assert_eq!(
        request(&["bot", "update", "--community", "C", "b", "new.zbot"]),
        BotRequest::Update {
            community: "C".into(),
            bot: Some("b".into()),
            source: Some(
                std::env::current_dir()
                    .unwrap()
                    .join("new.zbot")
                    .to_string_lossy()
                    .into_owned()
            )
        }
    );
    assert_eq!(
        request(&[
            "bot",
            "grant",
            "--community",
            "C",
            "b",
            "--permissions",
            "65536",
            "--capabilities",
            "timers"
        ]),
        BotRequest::Grant {
            community: "C".into(),
            bot: "b".into(),
            permissions: Some("65536".into()),
            capabilities: vec!["timers".into()],
        }
    );
    for sub in ["enable", "disable", "remove", "logs"] {
        assert!(
            matches!(
                p(&["bot", sub, "--community", "C", "b"]),
                Ok(Command::Bot { .. })
            ),
            "{sub}"
        );
    }
    assert!(matches!(
        p(&["bot", "logs", "--community", "C", "b", "--follow"]),
        Ok(Command::Bot { follow: true, .. })
    ));
}

#[test]
fn bad_bot_invocations_are_refused() {
    for args in [
        &["bot"][..],
        &["bot", "fly"],
        &["bot", "install", "x.zbot"],
        &["bot", "install", "--community", "C"],
        &["bot", "install", "--community", "C", "--grant", "root", "x"],
        &[
            "bot",
            "install",
            "--community",
            "C",
            "--grant",
            "network:LOCALHOST",
            "x",
        ],
        &[
            "bot",
            "install",
            "--community",
            "C",
            "--grant-all",
            "--grant",
            "timers",
            "x",
        ],
        &["bot", "info", "--community", "C"],
        &["bot", "update", "--community", "C", "b", "--all"],
        &["bot", "update", "--community", "C"],
        &["bot", "grant", "--community", "C", "b"],
        &[
            "bot",
            "grant",
            "--community",
            "C",
            "b",
            "--permissions",
            "lots",
        ],
        &["bot", "remove", "--community", "C", "a", "b"],
        &["bot", "list", "--config", "f", "--data-dir", "d"],
    ] {
        assert!(p(args).is_err(), "{args:?}");
    }
}

#[test]
fn bot_ids_may_start_with_a_dash() {
    let id = "-Bonj1URCKUlBjgdP0bkqw";
    let remove = |args: &[&str]| match request(args) {
        BotRequest::Remove { bot, .. } => bot,
        other => panic!("{other:?}"),
    };
    assert_eq!(remove(&["bot", "remove", "--community", "C", id]), id);
    assert_eq!(remove(&["bot", "remove", "--community", "C", "--", id]), id);
    assert_eq!(
        remove(&["bot", "remove", "--community", "C", "--bot", id]),
        id
    );
    assert_eq!(
        remove(&["bot", "remove", "--community", "C", "org.example.dj"]),
        "org.example.dj"
    );
    assert!(p(&["bot", "remove", "--community", "C", "-x"]).is_err());
}

#[test]
fn config_sets_and_clears_keys() {
    let r = request(&[
        "bot",
        "config",
        "--community",
        "C",
        "org.example.music",
        "--set",
        "media_server=http://127.0.0.1:8787",
        "--unset",
        "token",
    ]);
    assert_eq!(
        r,
        BotRequest::Config {
            community: "C".into(),
            bot: "org.example.music".into(),
            set: vec!["media_server=http://127.0.0.1:8787".into()],
            unset: vec!["token".into()],
        }
    );
    assert!(p(&["bot", "config", "--community", "C", "b", "--set", "novalue"]).is_err());
}

#[test]
fn config_values_can_come_from_a_file_or_stdin() {
    let c = p(&[
        "bot",
        "config",
        "--community",
        "C",
        "b",
        "--value-file",
        "token=/run/secrets/token",
        "--value-file",
        "other=-",
    ])
    .unwrap();
    let Command::Bot { value_files, .. } = c else {
        panic!("{c:?}")
    };
    assert_eq!(
        value_files,
        [
            ("token".to_owned(), PathBuf::from("/run/secrets/token")),
            ("other".to_owned(), PathBuf::from("-")),
        ]
    );
    let bad = |v: &str| p(&["bot", "config", "--community", "C", "b", "--value-file", v]);
    assert!(bad("token").is_err() && bad("=f").is_err() && bad("k=").is_err());
    let twice = [
        "bot",
        "config",
        "--community",
        "C",
        "b",
        "--value-file",
        "a=-",
        "--value-file",
        "b=-",
    ];
    assert!(p(&twice).is_err());
    assert!(
        p(&[
            "bot",
            "info",
            "--community",
            "C",
            "b",
            "--value-file",
            "a=f"
        ])
        .is_err()
    );
}

#[test]
fn a_value_file_becomes_a_setting_without_its_newline() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("token");
    std::fs::write(&file, "s3cret\n").unwrap();
    let req = BotRequest::Config {
        community: "C".into(),
        bot: "b".into(),
        set: vec!["a=1".into()],
        unset: vec![],
    };
    let req = super::bot::with_value_files(req, &[("token".into(), file)]).unwrap();
    let BotRequest::Config { set, .. } = req else {
        panic!()
    };
    assert_eq!(set, ["a=1", "token=s3cret"]);
    let big = dir.path().join("big");
    std::fs::write(&big, vec![b'x'; 4097]).unwrap();
    let req = BotRequest::Config {
        community: "C".into(),
        bot: "b".into(),
        set: vec![],
        unset: vec![],
    };
    assert!(super::bot::with_value_files(req, &[("k".into(), big)]).is_err());
}
