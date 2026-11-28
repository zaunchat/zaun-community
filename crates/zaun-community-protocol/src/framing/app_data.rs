//! How one frame message travels as SimpleX application data (specification §5.1): content type [`DATA_TAG`], the frame text under [`FRAME_KEY`], and the fixed [`FALLBACK_TEXT`] an app without Zaun shows.

use serde_json::{Map, Value};

/// The content type of a frame message (`MsgContent` `type`).
pub const DATA_TAG: &str = "zaun";

/// The data key holding the frame message text.
pub const FRAME_KEY: &str = "f";

/// What an app that does not know [`DATA_TAG`] shows. Fixed: it never carries frame content.
pub const FALLBACK_TEXT: &str = "Zaun community data (open it in a Zaun app)";

/// The application data that carries the frame message `frame`.
#[must_use]
pub fn data(frame: &str) -> Map<String, Value> {
    let mut json = Map::new();
    json.insert(FRAME_KEY.to_owned(), Value::String(frame.to_owned()));
    json
}

/// The frame message text in application data of content type `tag`, or `None` when it is not
/// a Zaun frame. Keys other than [`FRAME_KEY`] are ignored, for later additions.
#[must_use]
pub fn frame<'a>(tag: &str, json: &'a Map<String, Value>) -> Option<&'a str> {
    if tag != DATA_TAG {
        return None;
    }
    json.get(FRAME_KEY).and_then(Value::as_str)
}
