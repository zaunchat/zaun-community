//! The application-data carrier of a frame message (specification §5.1).

use serde_json::{Map, Value};
use zaun_community_protocol::framing::app_data::{DATA_TAG, FRAME_KEY, data, frame};

#[test]
fn a_frame_round_trips_and_other_data_is_not_a_frame() {
    let json = data("zaun:1:{\"a\":1}");
    assert_eq!(frame(DATA_TAG, &json), Some("zaun:1:{\"a\":1}"));
    assert_eq!(frame("other", &json), None);
    let mut number = Map::new();
    number.insert(FRAME_KEY.to_owned(), Value::from(1));
    assert_eq!(frame(DATA_TAG, &number), None);
    assert_eq!(frame(DATA_TAG, &Map::new()), None);
}

#[test]
fn extra_keys_are_ignored() {
    let mut json = data("zaun:1:{}");
    json.insert("later".to_owned(), Value::Bool(true));
    assert_eq!(frame(DATA_TAG, &json), Some("zaun:1:{}"));
}
