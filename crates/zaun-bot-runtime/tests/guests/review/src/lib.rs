//! Test bot built against zaun:bot@0.4.0, for the runtime's guest tests: a word filter on
//! `on-review`. `forbidden` is blocked from anyone; otherwise a member with `MANAGE_MESSAGES`
//! in the channel is let through whatever it writes (the bot's choice: the host skips nobody),
//! and for the others `badword` blocks, `spam` flags, `loop` never returns, `trap` traps, and
//! an edit is blocked with its previous text so a test can see it arrived. Everything else is
//! allowed.

wit_bindgen::generate!({ world: "bot", path: "../../../wit/0.4.0" });

use zaun::bot::types::ReviewKind;

/// `MANAGE_MESSAGES` (permissions.md §1).
const MANAGE_MESSAGES: u64 = 1 << 18;

struct Filter;

impl Guest for Filter {
    fn init(_config: Vec<(String, String)>) -> Registration {
        Registration { commands: Vec::new() }
    }

    fn on_config_change(_config: Vec<(String, String)>) {}

    fn on_event(_event: Event) {}

    fn on_interaction(_i: Interaction) {}

    fn on_autocomplete(_i: Interaction) -> Vec<Choice> {
        Vec::new()
    }

    fn on_timer(_id: u64, _tag: String) {}

    fn on_voice_event(_event: VoiceEvent) {}

    fn on_review(item: ReviewItem) -> Verdict {
        // §8.16: the stickers a post carries reach the bot by id.
        if item.sticker_ids.iter().any(|s| s == "s-banned") {
            return Verdict::Block(format!("sticker {} is not allowed", item.sticker_ids.len()));
        }
        if item.content.contains("forbidden") {
            return Verdict::Block("that word is forbidden".to_owned());
        }
        if item.author_permissions & MANAGE_MESSAGES != 0 {
            return Verdict::Allow;
        }
        if matches!(item.kind, ReviewKind::Edit) {
            let before = item.previous_content.unwrap_or_default();
            return Verdict::Block(format!("edit of {before:?} by {}", item.author_id));
        }
        let text = item.content.to_lowercase();
        if text.contains("loop") {
            let mut n: u64 = 0;
            loop {
                n = std::hint::black_box(n.wrapping_add(1));
            }
        }
        if text.contains("trap") {
            panic!("trap");
        }
        if text.contains("badword") {
            return Verdict::Block("no bad words here".to_owned());
        }
        if text.contains("spam") {
            return Verdict::Flag(format!("{} attachment(s), looks like spam", item.attachments.len()));
        }
        Verdict::Allow
    }
}

export!(Filter);
