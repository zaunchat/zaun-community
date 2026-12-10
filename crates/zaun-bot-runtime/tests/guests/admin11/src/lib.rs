//! Test bot built against zaun:bot@1.1.0, driven by messages, for the runtime's guest tests:
//! a message `<its member id> <command> [a] [b]` calls one 1.1.0 import and logs its outcome
//! (`<command> ok …` or `<command> <code> <detail>`).

wit_bindgen::generate!({ world: "bot", path: "../../../wit/1.1.0" });

use std::cell::RefCell;

use zaun::bot::automod::{AutomodAction, AutomodTrigger, KeywordTrigger, NewAutomodRule};
use zaun::bot::community_settings::CommunityEdit;
use zaun::bot::expressions::{ExpressionKind, NewExpression};
use zaun::bot::invites::NewInvite;
use zaun::bot::roles::{NewRole, RoleEdit, RolePosition};
use zaun::bot::search::SearchQuery;
use zaun::bot::types::{HostError, MessageBody, MessageFlags};
use zaun::bot::{
    access, attachments, audit, automod, community, community_settings, expressions, invites,
    log, messages, presences, reactions, roles, search, storage, voice_moderation,
};

thread_local! {
    static ME: RefCell<String> = const { RefCell::new(String::new()) };
}

struct Admin;

fn outcome<T>(name: &str, r: Result<T, HostError>, ok: impl FnOnce(T) -> String) -> String {
    match r {
        Ok(v) => format!("{name} ok {}", ok(v)).trim_end().to_owned(),
        Err(e) => format!("{name} {} {}", e.code, e.detail.unwrap_or_default())
            .trim_end()
            .to_owned(),
    }
}

fn none<T>(_: T) -> String {
    String::new()
}

fn query(content: &str) -> SearchQuery {
    SearchQuery {
        content: Some(content.to_owned()),
        author_ids: Vec::new(),
        mentions: Vec::new(),
        has: vec!["link".to_owned()],
        channel_ids: Vec::new(),
        author_type: None,
        before: None,
        after: None,
        sort: None,
        limit: Some(5),
        cursor: None,
    }
}

/// Uploads a file to `channel`, posts it, then downloads it whole and its bytes 6 to 8.
fn upload_get(channel: &str) -> Result<String, HostError> {
    let id = messages::upload(channel, "note.txt", "text/plain", b"hello bot file")?;
    let body = MessageBody {
        content: Some("a file".to_owned()),
        embeds: Vec::new(),
        components: Vec::new(),
        attachments: vec![id.clone()],
        mentions: None,
        flags: MessageFlags::empty(),
    };
    messages::send(channel, &body, None)?;
    let whole = attachments::download(channel, &id)?;
    let part = attachments::read(channel, &id, 6, 3)?;
    Ok(format!(
        "{} {}",
        String::from_utf8_lossy(&whole),
        String::from_utf8_lossy(&part)
    ))
}

fn run(command: &str, a: &str, b: &str) -> String {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    match command {
        "role-create" => outcome(command, roles::create(&NewRole {
            name: a.to_owned(),
            color: Some(0x00ff00),
            hoist: true,
            mentionable: false,
            permissions: 1 | (1 << 16),
        }), |r| r.role_id),
        "role-edit" => outcome(command, roles::edit(a, &RoleEdit {
            name: some(b),
            color: Some(None),
            hoist: None,
            mentionable: Some(true),
            permissions: None,
        }), |r| r.name),
        "role-reorder" => outcome(
            command,
            roles::reorder(&[RolePosition { role_id: a.to_owned(), position: 2 }]),
            none,
        ),
        "mute" => outcome(command, voice_moderation::mute(a, true), none),
        "move" => outcome(command, voice_moderation::move_(a, b), none),
        "automod-create" => outcome(command, automod::create(&NewAutomodRule {
            name: a.to_owned(),
            enabled: true,
            trigger: AutomodTrigger::Keyword(KeywordTrigger {
                keywords: vec!["*spam*".to_owned()],
                regex: Vec::new(),
                allow: Vec::new(),
            }),
            actions: vec![AutomodAction::Block(None), AutomodAction::Alert(b.to_owned())],
            exempt_roles: Vec::new(),
            exempt_channels: Vec::new(),
        }), |r| r.rule_id),
        "automod-list" => outcome(command, automod::list(), |l| {
            l.iter()
                .map(|r| match &r.trigger {
                    AutomodTrigger::MentionSpam(n) => format!("{}:mentions:{n}:{}", r.name, r.actions.len()),
                    _ => format!("{}:other", r.name),
                })
                .collect::<Vec<_>>()
                .join(",")
        }),
        "invite" => outcome(command, invites::create(&NewInvite {
            channel_id: some(a),
            max_uses: Some(5),
            max_age_s: Some(3_600),
        }), |i| format!("{} {}", i.invite_id, i.link)),
        "download" => outcome(command, attachments::download(a, b), |bytes| {
            String::from_utf8_lossy(&bytes).into_owned()
        }),
        "read" => outcome(command, attachments::read(a, b, 2, 3), |bytes| {
            String::from_utf8_lossy(&bytes).into_owned()
        }),
        "upload-get" => outcome(command, upload_get(a), |text| text),
        "get" => outcome(command, messages::get(a, b), |m| format!("{} {}", m.message_id, m.content)),
        "reactors" => outcome(command, reactions::list(a, b, "👍", None, 10), |l| l.join(",")),
        "clear" => outcome(command, reactions::clear(a, b, None), none),
        "search" => outcome(command, search::messages(&query(a)), |p| {
            format!("{} {}", p.total, p.messages.len())
        }),
        "about" => outcome(command, community_settings::get(), |i| {
            format!("{} {} {}", i.name, i.member_count, i.review_failure)
        }),
        "slowmode" => outcome(command, community_settings::edit(&CommunityEdit {
            system_channel_id: Some(None),
            default_slowmode_s: Some(5),
        }), |i| i.name),
        "find" => outcome(command, community::search_members(a, 10), |l| {
            l.iter().map(|m| m.display_name.clone()).collect::<Vec<_>>().join(",")
        }),
        "with-role" => outcome(command, community::members_with_role(a, None, 10), |l| {
            l.len().to_string()
        }),
        "perms-of" => outcome(command, access::permissions_of(a, some(b).as_deref()), |p| p.to_string()),
        "my-perms" => outcome(command, access::my_permissions(some(a).as_deref()), |p| p.to_string()),
        "presence" => outcome(command, presences::get(a), |p| p.status),
        "emoji" => outcome(command, expressions::create(&NewExpression {
            kind: ExpressionKind::Emoji,
            name: a.to_owned(),
            mime: "image/png".to_owned(),
            image: vec![7u8; 50_000],
            description: None,
            tag: None,
        }), |e| e.expression_id),
        "audit" => outcome(command, audit::query(&audit::AuditQuery {
            before: None,
            limit: 10,
            action: some(a),
            actor: None,
            target: some(b),
        }), |l| l.len().to_string()),
        "count" => outcome(command, storage::increment(a, 3), |n| n.to_string()),
        "cas" => outcome(command, storage::compare_and_set(a, None, Some(b.as_bytes())), |set| set.to_string()),
        "expiring" => outcome(command, storage::set_expiring(a, b.as_bytes(), 60_000), none),
        other => format!("{other} unknown"),
    }
}

impl Guest for Admin {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration { commands: Vec::new() }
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
                run(command, a, b)
            }
            Event::Other(raw) => format!("other {}", raw.kind),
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

export!(Admin);
