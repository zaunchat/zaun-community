//! Test bot built against zaun:bot@0.5.0, a moderator driven by messages, for the runtime's
//! guest tests and zaun-host's end-to-end test. A message `<its member id> <command> [arg]`
//! runs one command, logs its outcome (`<command> ok …` or `<command> <code> <detail>`) and
//! says it in the channel:
//! `ban <member>`, `unban <member>`, `name <member>`, `purge <author>` (history, then one
//! bulk delete of that author's messages), `audit` (its `member.ban` entries), `roles` and
//! `channels`. Every 0.5.0 event is logged too: bans, unbans, an edit's text before, voice
//! states, invitations and members' custom status.

wit_bindgen::generate!({ world: "bot", path: "../../../wit/0.5.0" });

use std::cell::RefCell;

use zaun::bot::types::{HostError, Message, MessageBody, MessageFlags};
use zaun::bot::{audit, community, log, messages};

thread_local! {
    static ME: RefCell<String> = const { RefCell::new(String::new()) };
}

struct Echo5;

fn text(t: &str) -> MessageBody {
    MessageBody {
        content: Some(t.to_owned()),
        embeds: Vec::new(),
        components: Vec::new(),
        attachments: Vec::new(),
        mentions: None,
        flags: MessageFlags::empty(),
    }
}

fn say(line: &str) {
    log::write(log::Level::Info, line);
}

fn outcome<T>(name: &str, r: Result<T, HostError>, ok: impl FnOnce(T) -> String) -> String {
    match r {
        Ok(v) => format!("{name} ok {}", ok(v)).trim_end().to_owned(),
        Err(e) => format!("{name} {} {}", e.code, e.detail.unwrap_or_default())
            .trim_end()
            .to_owned(),
    }
}

/// `purge <author>`: the author's messages among the last 100, deleted at once.
fn purge(channel: &str, author: &str) -> Result<Vec<String>, HostError> {
    let page: Vec<Message> = messages::history(channel, None, 100)?;
    let ids: Vec<String> = page
        .into_iter()
        .filter(|m| m.author_id == author)
        .map(|m| m.message_id)
        .collect();
    if ids.is_empty() {
        return Ok(ids);
    }
    messages::bulk_delete(channel, &ids)
}

fn run(channel: &str, command: &str, arg: &str) -> String {
    match command {
        "ban" => outcome("ban", community::ban(arg, Some("spam"), Some(60)), |()| String::new()),
        "unban" => outcome("unban", community::unban(arg, Some("appeal")), |()| String::new()),
        "name" => outcome("name", community::set_display_name(arg, "Renamed"), |()| String::new()),
        "purge" => outcome("purge", purge(channel, arg), |ids| ids.len().to_string()),
        "audit" => outcome(
            "audit",
            audit::list(None, 10, Some("member.ban"), None),
            |list| {
                list.iter()
                    .map(|e| format!("{}:{}", e.action, e.actor_id.clone().unwrap_or_default()))
                    .collect::<Vec<_>>()
                    .join(",")
            },
        ),
        "roles" => outcome("roles", community::list_roles(), |r| r.len().to_string()),
        "channels" => outcome("channels", community::list_channels(), |c| c.len().to_string()),
        other => format!("{other} unknown"),
    }
}

impl Guest for Echo5 {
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
                let line = run(&m.message.channel_id, command, words.next().unwrap_or_default());
                // Said in the channel too, so a moderator above can purge it.
                let _ = messages::send(&m.message.channel_id, &text(&line), None);
                line
            }
            Event::MessageUpdated(u) => format!(
                "updated {} before={} after={}",
                u.message.message_id,
                u.before.unwrap_or_default(),
                u.message.content
            ),
            Event::MemberBanned(b) => format!(
                "banned {} by {} {}",
                b.member_id,
                b.by.unwrap_or_default(),
                b.reason.unwrap_or_default()
            ),
            Event::MemberUnbanned(u) => {
                format!("unbanned {} by {}", u.member_id, u.by.unwrap_or_default())
            }
            Event::VoiceStateUpdated(s) => format!(
                "voice {} {} mute={}",
                s.member_id,
                s.channel_id.unwrap_or_else(|| "-".to_owned()),
                s.self_mute
            ),
            Event::InviteCreated(i) => format!("invite {} by {}", i.invite_id, i.by.unwrap_or_default()),
            Event::InviteUsed(u) => format!("invite used {} by {}", u.invite_id, u.member_id),
            Event::MemberUpdated(m) => format!(
                "member {} status={}",
                m.member_id,
                m.status_text.unwrap_or_default()
            ),
            _ => return,
        };
        say(&line);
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

export!(Echo5);
