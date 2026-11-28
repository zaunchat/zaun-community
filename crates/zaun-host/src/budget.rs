//! The per-message frame budget over `simplex-client` (specification §5.1).
//!
//! A frame message travels as application data (`transport::wire`): its text is the value of
//! one key in the `x.msg.new` content, next to the content type and the fallback text.
//! `simplex-client` refuses a direct message whose chat-message JSON exceeds
//! [`MAX_ENCODED_MSG_LENGTH`] (15 602 B), and a body to a post-quantum connection must fit
//! [`MAX_ENCODED_MSG_LENGTH_PQ`] (13 380 B) as sent, compressed if need be
//! (`engine/requests/size.rs`, `chat/codec.rs`). The frame text sits inside a JSON string, so
//! each `"` or `\` of the envelope JSON doubles; valid JSON text has no other character that
//! grows. The budget therefore halves what is left after the chat-message wrapper:
//!
//! - worst case escaping: `2 × budget + wrapper ≤ 15 602`;
//! - incompressible text without escapes: `budget + wrapper ≤ 13 380`, sent uncompressed.
//!
//! The tests below check both against the real `simplex_client::chat` encoder.

use simplex_client::limits::{MAX_ENCODED_MSG_LENGTH, MAX_ENCODED_MSG_LENGTH_PQ};

/// Bytes reserved for the `x.msg.new` wrapper around the frame text (version, `msgId`, event
/// name, content type, fallback text, data key and a disappearing-message `ttl`); the tests
/// measure the real overhead.
pub const WRAPPER_RESERVE: usize = 256;

/// The largest frame text, in UTF-8 bytes, that one SimpleX message always carries: 7 673.
pub const TEXT_BUDGET: usize = (MAX_ENCODED_MSG_LENGTH - WRAPPER_RESERVE) / 2;

const _: () = assert!(TEXT_BUDGET + WRAPPER_RESERVE <= MAX_ENCODED_MSG_LENGTH_PQ);
const _: () = assert!(TEXT_BUDGET >= zaun_community_protocol::framing::MIN_BUDGET);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::wire;
    use simplex_client::chat::container::MsgContainer;
    use simplex_client::chat::{ChatEvent, ChatMessage, app_data, encode_chat_message};
    use simplex_client::limits::check;
    use simplex_client::{ChatRef, Request};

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

    #[test]
    fn worst_case_texts_at_the_budget_are_sent() {
        let quotes = "\"".repeat(TEXT_BUDGET);
        let backslashes = "\\".repeat(TEXT_BUDGET);
        let mixed: String = noise(TEXT_BUDGET)
            .chars()
            .enumerate()
            .map(|(i, c)| if i % 3 == 0 { '"' } else { c })
            .collect();
        for text in [&quotes, &backslashes, &noise(TEXT_BUDGET), &mixed] {
            assert_eq!(text.len(), TEXT_BUDGET);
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

    #[test]
    fn the_budget_is_tight_for_escaped_text() {
        // Well past the budget, escaped text no longer fits: the test can tell.
        assert!(!fits(&"\"".repeat(TEXT_BUDGET + WRAPPER_RESERVE / 2 + 1)));
        assert!(!fits(&noise(MAX_ENCODED_MSG_LENGTH)));
    }
}
