use std::time::Duration;

use super::*;

fn bot(n: u8) -> BotId {
    BotId::from_bytes([n; 16])
}

#[test]
fn an_unanswered_interaction_is_logged_once_after_the_limit() {
    let mut w = Watch::default();
    w.delivered(bot(1), "a".into(), 1_000);
    w.delivered(bot(1), "b".into(), 2_000);
    w.delivered(bot(2), "c".into(), 1_000);
    w.answered("c");
    assert!(w.stuck(1_000 + STUCK_MS - 1).is_empty());
    let got = w.stuck(2_000 + STUCK_MS);
    assert_eq!(
        got,
        [Stuck {
            bot: bot(1),
            interaction: "a".into(),
            age_ms: STUCK_MS + 1_000,
            others: 1,
        }]
    );
    // Logged once, and the next one waits for the bot's quiet period.
    w.delivered(bot(1), "d".into(), 3_000);
    assert!(w.stuck(3_000 + STUCK_MS).is_empty());
    assert_eq!(w.stuck(2_000 + STUCK_MS + WARN_EVERY_MS).len(), 1);
    assert!(w.stuck(2_000 + STUCK_MS + 2 * WARN_EVERY_MS).is_empty());
    w.forget_bot(bot(1));
    assert!(w.pending.is_empty());
}

#[test]
fn lines_per_bot_are_rate_limited() {
    let mut e = Every::default();
    assert!(e.due(bot(1), 0));
    assert!(!e.due(bot(1), WARN_EVERY_MS - 1));
    assert!(e.due(bot(2), 1));
    assert!(e.due(bot(1), WARN_EVERY_MS));
}

#[test]
fn the_stage_comes_from_the_bot_threads_status() {
    assert!(stage(None).contains("not loaded"));
    let busy = Some(BotStatus {
        queued: 3,
        busy_for: Some(Duration::from_secs(42)),
    });
    assert!(stage(busy).contains("one call for 42 s"));
    let idle = |queued| {
        Some(BotStatus {
            queued,
            busy_for: None,
        })
    };
    assert!(stage(idle(2)).contains("2 inputs waiting and its thread idle"));
    assert!(stage(idle(0)).contains("sent no answer"));
}

#[test]
fn answers_name_their_interaction() {
    assert_eq!(
        interaction_of("interaction.respond", r#"{"interaction_id":"x","type":4}"#),
        Some("x".into())
    );
    assert_eq!(
        interaction_of("message.send", r#"{"interaction_id":"x"}"#),
        None
    );
    assert_eq!(interaction_of("interaction.respond", "nope"), None);
}
