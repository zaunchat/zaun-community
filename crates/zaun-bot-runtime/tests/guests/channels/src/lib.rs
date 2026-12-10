//! Test bot built against zaun:bot@1.0.0, a channel manager driven by messages, for the
//! runtime's guest tests. A message `<its member id> <command> [args]` runs one command and
//! logs its outcome (`<command> ok …` or `<command> <code> <detail>`):
//!
//! - `create <name> [category]`: a text channel (in the category when given) that
//!   `@everyone` cannot view and the bot can (view, send);
//! - `rename <channel> <name>`, `lock <channel>`, `delete <channel>`;
//! - `allow <channel> <member>`: the member may view and send; `forget <channel> <member>`
//!   removes the member's override;
//! - `overrides <channel>`: the channel's overrides as `<r|m>:<id>:<allow>:<deny>`.

wit_bindgen::generate!({ world: "bot", path: "../../../wit/1.0.0" });

use std::cell::RefCell;

use zaun::bot::types::{
    ChannelEdit, HostError, NewChannel, OverrideTarget, PermissionOverride,
};
use zaun::bot::{channels, log};

thread_local! {
    static ME: RefCell<String> = const { RefCell::new(String::new()) };
}

const EVERYONE: &str = "AAAAAAAAAAAAAAAAAAAAAA";
const VIEW: u64 = 1;
const SEND: u64 = 1 << 16;

struct Channels;

fn outcome<T>(name: &str, r: Result<T, HostError>, ok: impl FnOnce(T) -> String) -> String {
    match r {
        Ok(v) => format!("{name} ok {}", ok(v)).trim_end().to_owned(),
        Err(e) => format!("{name} {} {}", e.code, e.detail.unwrap_or_default())
            .trim_end()
            .to_owned(),
    }
}

const fn edit() -> ChannelEdit {
    ChannelEdit {
        name: None,
        topic: None,
        parent_id: None,
        slowmode_s: None,
        locked: None,
        sync_with_parent: None,
    }
}

fn shown(o: &PermissionOverride) -> String {
    let (kind, id) = match &o.target {
        OverrideTarget::Role(id) => ("r", id),
        OverrideTarget::Member(id) => ("m", id),
    };
    format!("{kind}:{id}:{}:{}", o.allow, o.deny)
}

fn run(me: &str, command: &str, a: &str, b: &str) -> String {
    match command {
        "create" => {
            let new = NewChannel {
                kind: "text".to_owned(),
                name: a.to_owned(),
                topic: Some("private".to_owned()),
                parent_id: (!b.is_empty()).then(|| b.to_owned()),
                position: None,
                slowmode_s: None,
                overrides: Some(vec![
                    PermissionOverride {
                        target: OverrideTarget::Role(EVERYONE.to_owned()),
                        allow: 0,
                        deny: VIEW,
                    },
                    PermissionOverride {
                        target: OverrideTarget::Member(me.to_owned()),
                        allow: VIEW | SEND,
                        deny: 0,
                    },
                ]),
            };
            outcome("create", channels::create(&new), |c| {
                format!("{} {}", c.channel_id, c.name)
            })
        }
        "rename" => {
            let e = ChannelEdit {
                name: Some(b.to_owned()),
                topic: Some(None),
                ..edit()
            };
            outcome("rename", channels::edit(a, &e), |c| c.name)
        }
        "lock" => {
            let e = ChannelEdit {
                locked: Some(true),
                ..edit()
            };
            outcome("lock", channels::edit(a, &e), |c| c.channel_id)
        }
        "delete" => outcome("delete", channels::delete(a), |()| String::new()),
        "allow" => {
            let set = [PermissionOverride {
                target: OverrideTarget::Member(b.to_owned()),
                allow: VIEW | SEND,
                deny: 0,
            }];
            outcome("allow", channels::set_overrides(a, &set, &[]), |()| {
                String::new()
            })
        }
        "forget" => {
            let remove = [OverrideTarget::Member(b.to_owned())];
            outcome("forget", channels::set_overrides(a, &[], &remove), |()| {
                String::new()
            })
        }
        "overrides" => outcome("overrides", channels::overrides(a), |list| {
            list.iter().map(shown).collect::<Vec<_>>().join(",")
        }),
        other => format!("{other} unknown"),
    }
}

impl Guest for Channels {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration {
            commands: Vec::new(),
        }
    }

    fn on_config_change(_config: Vec<(String, String)>) {}

    fn on_event(event: Event) {
        let line = match event {
            Event::Ready(r) => {
                ME.with(|m| *m.borrow_mut() = r.member_id.clone());
                format!("ready {}", r.member_id)
            }
            Event::MessageCreated(m) => {
                let me = ME.with(|m| m.borrow().clone());
                let mut words = m.message.content.split_whitespace();
                if me.is_empty() || words.next() != Some(me.as_str()) {
                    return;
                }
                let command = words.next().unwrap_or_default();
                let a = words.next().unwrap_or_default();
                let b = words.next().unwrap_or_default();
                run(&me, command, a, b)
            }
            _ => return,
        };
        log::write(log::Level::Info, &line);
    }

    fn on_interaction(_i: Interaction) {}

    fn on_autocomplete(_i: Interaction) -> Vec<Choice> {
        Vec::new()
    }

    fn on_timer(_id: u64, _tag: String) {}

    fn on_voice_event(_event: VoiceEvent) {}

    fn on_review(_item: ReviewItem) -> Verdict {
        Verdict::Allow
    }
}

export!(Channels);
