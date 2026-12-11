//! The 1.2.0 guest (`tests/guests/members12`, world `bot-sdk`): a bot that exports
//! `event-members` gets every event through it, with the members the engine put in the bot's
//! copy of the envelope (`body.members`), and none for events that name nobody.

use std::sync::OnceLock;

use serde_json::json;
use zaun_bot_runtime::{BotInput, Capabilities, Limits, RuntimeReport};

use super::{Bot, build, enabled, start_with};

fn guest_members12() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("members12"))
}

fn logs(bot: &Bot, line: &str) {
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line: l, .. } if l == line));
}

#[test]
fn a_1_2_0_guest_gets_the_members_an_event_names() {
    if !enabled() {
        return;
    }
    let bot = start_with(
        guest_members12(),
        Capabilities::default(),
        Limits::default(),
        Vec::new(),
    );
    let ready = json!({"type": "bot.ready",
        "body": {"bot_id": "bot1", "member_id": "BOT", "community_id": "C"}});
    bot.runtime
        .deliver("bot1", BotInput::Event(ready.to_string()))
        .unwrap();
    logs(&bot, "members ready");

    let message = json!({"type": "message.created", "channel_id": "c1", "sequence": 1,
        "timestamp": 2, "body": {"message_id": "m1", "author_id": "A", "content": "hi",
        "members": [{"member_id": "A", "bot_id": "B7", "display_name": "Helper",
                     "role_ids": ["R1", "R2"]}]}});
    bot.runtime
        .deliver("bot1", BotInput::Event(message.to_string()))
        .unwrap();
    logs(&bot, "members message A:bot:Helper:R1+R2");

    let reaction = json!({"type": "reaction.added", "channel_id": "c1", "sequence": 2,
        "body": {"message_id": "m1", "emoji": "👍", "member_id": "P",
        "members": [{"member_id": "P", "display_name": "Pat", "role_ids": []}]}});
    bot.runtime
        .deliver("bot1", BotInput::Event(reaction.to_string()))
        .unwrap();
    logs(&bot, "members reaction P:person:Pat:");
}
