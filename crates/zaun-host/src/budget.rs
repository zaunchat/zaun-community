//! The per-message frame budget over `simplex-client` (specification §5.1).
//!
//! A frame message travels as application data (`transport::wire`): its text is the value of
//! one key in the `x.msg.new` content, next to the content type and the fallback text.
//! `simplex-client` refuses a direct message whose chat-message JSON exceeds
//! [`MAX_ENCODED_MSG_LENGTH`] (15 602 B), and a body to a post-quantum connection must fit
//! [`MAX_ENCODED_MSG_LENGTH_PQ`] (13 380 B) as sent, compressed if need be
//! (`engine/requests/size.rs`, `chat/codec.rs`). The frame text sits inside a JSON string, so
//! each `"` or `\` of the envelope JSON doubles. The frame encoder measures every message as
//! written there (`framing::escaped_len`), so the budget is what is left after the
//! chat-message wrapper under the smaller limit:
//!
//! - `budget + wrapper ≤ 13 380`: any text, escaped, is sent uncompressed to a post-quantum
//!   connection, and its chat-message JSON is within `15 602`.
//!
//! The tests below check both against the real `simplex_client::chat` encoder.

use simplex_client::limits::{MAX_ENCODED_MSG_LENGTH, MAX_ENCODED_MSG_LENGTH_PQ};

/// Bytes reserved for the `x.msg.new` wrapper around the frame text (version, `msgId`, event
/// name, content type, fallback text, data key and a disappearing-message `ttl`); the tests
/// measure the real overhead.
pub const WRAPPER_RESERVE: usize = 256;

/// The largest frame text, in bytes as written inside a JSON string, that one SimpleX message
/// always carries: 13 124.
pub const TEXT_BUDGET: usize = MAX_ENCODED_MSG_LENGTH_PQ - WRAPPER_RESERVE;

const _: () = assert!(TEXT_BUDGET + WRAPPER_RESERVE <= MAX_ENCODED_MSG_LENGTH_PQ);
const _: () = assert!(TEXT_BUDGET + WRAPPER_RESERVE <= MAX_ENCODED_MSG_LENGTH);
const _: () = assert!(TEXT_BUDGET >= zaun_community_protocol::framing::MIN_BUDGET);
// The protocol client's default (which cannot depend on `simplex-client`) is this budget.
const _: () = assert!(TEXT_BUDGET == zaun_community_protocol::client::DEFAULT_TEXT_BUDGET);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::wire;
    use simplex_client::chat::container::MsgContainer;
    use simplex_client::chat::{ChatEvent, ChatMessage, app_data, encode_chat_message};
    use simplex_client::limits::check;
    use simplex_client::{ChatRef, Request};
    use zaun_community_protocol::framing::escaped_len;

    /// The message `simplex-client`'s `send_data` builds for a frame.
    fn message(text: &str) -> ChatMessage {
        let content = app_data::content(wire::DATA_TAG, &wire::data(text), wire::FALLBACK_TEXT);
        let mut container = MsgContainer::simple(content);
        container.ttl = Some(i64::MAX);
        ChatMessage::new(ChatEvent::MsgNew(container)).unwrap()
    }

    /// Encodes as `simplex-client` does before sending: size check, then PQ and non-PQ bodies.
    fn fits(text: &str) -> bool {
        let msg = message(text);
        msg.to_json().unwrap().len() <= MAX_ENCODED_MSG_LENGTH
            && encode_chat_message(&msg, true).is_ok()
            && encode_chat_message(&msg, false).is_ok()
    }

    /// Deterministic printable ASCII with no character JSON escapes: hard to compress.
    fn noise(len: usize) -> String {
        let mut x: u32 = 0x9E37_79B9;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                let c = b'#' + u8::try_from(x % 57).unwrap();
                char::from(if c == b'\\' { b'x' } else { c })
            })
            .collect()
    }

    #[test]
    fn the_wrapper_fits_its_reserve() {
        let overhead = message("").to_json().unwrap().len();
        assert!(overhead <= WRAPPER_RESERVE, "wrapper is {overhead} bytes");
    }

    /// `framing::escaped_len` is what the frame text adds to the real chat-message JSON.
    #[test]
    fn escaped_len_is_what_the_encoder_writes() {
        let empty = message("").to_json().unwrap().len();
        for text in [
            "plain",
            "\"",
            "\\",
            "/",
            "\u{1}\u{1f}\u{7f}",
            "\n\r\t\u{8}\u{c}",
            "\u{2028}\u{2029}",
            "日本語",
            "😀",
            "<a&b>'",
        ] {
            let grew = message(text).to_json().unwrap().len() - empty;
            assert_eq!(escaped_len(text), grew, "{text:?}");
        }
    }

    #[test]
    fn worst_case_texts_at_the_budget_are_sent() {
        let quotes = "\"".repeat(TEXT_BUDGET / 2);
        let backslashes = "\\".repeat(TEXT_BUDGET / 2);
        let controls = "\u{1}".repeat(TEXT_BUDGET / 6);
        let wide = "日".repeat(TEXT_BUDGET / 3);
        let mixed: String = noise(TEXT_BUDGET * 3 / 4)
            .chars()
            .enumerate()
            .map(|(i, c)| if i % 3 == 0 { '"' } else { c })
            .collect();
        for text in [
            &quotes,
            &backslashes,
            &controls,
            &wide,
            &noise(TEXT_BUDGET),
            &mixed,
        ] {
            let len = escaped_len(text);
            assert!(len <= TEXT_BUDGET && len + 6 > TEXT_BUDGET, "{len}");
            assert!(fits(text));
            let send = Request::SendData {
                chat: ChatRef::Direct(1),
                tag: wire::DATA_TAG.to_owned(),
                json: wire::data(text),
                fallback_text: wire::FALLBACK_TEXT.to_owned(),
            };
            assert!(check(&send).is_ok());
        }
    }

    /// Every message of a framed envelope fits, whatever its mix of characters.
    #[test]
    fn every_fragment_of_a_large_envelope_is_sent() {
        let body: String = noise(40_000)
            .chars()
            .enumerate()
            .map(|(i, c)| match i % 97 {
                0 => '"',
                1 => '\\',
                2 => '\u{1}',
                3 => '日',
                _ => c,
            })
            .collect();
        let json = serde_json::json!({ "v": 1, "type": "response", "body": body }).to_string();
        let id = zaun_community_protocol::framing::FragId::from_bytes([7; 8]);
        let frame = zaun_community_protocol::framing::encode(&json, TEXT_BUDGET, id).unwrap();
        for m in frame.messages() {
            assert!(escaped_len(m) <= TEXT_BUDGET);
            assert!(fits(m));
        }
        // A message is cut by what it costs, not by the worst case: about 1.1 bytes per byte here.
        assert!(frame.messages().len() <= json.len() / (TEXT_BUDGET * 4 / 5) + 1);
    }

    #[test]
    fn the_budget_is_tight_for_escaped_text() {
        // Well past the budget, text no longer fits: the test can tell.
        assert!(!fits(&"\"".repeat(MAX_ENCODED_MSG_LENGTH / 2 + 1)));
        assert!(!fits(&noise(MAX_ENCODED_MSG_LENGTH)));
    }
}
