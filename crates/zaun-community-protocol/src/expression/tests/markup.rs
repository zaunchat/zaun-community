use crate::command::object::{Expression, ExpressionKind};
use crate::expression::{EmojiRef, Segment, find, rev, segments, with_fallbacks};
use crate::ids::ExpressionId;

fn id(n: u8) -> ExpressionId {
    ExpressionId::from_bytes([n; 16])
}

#[test]
fn a_reference_round_trips_and_the_longest_fits_a_reaction() {
    let r = EmojiRef {
        animated: true,
        name: "x".repeat(32),
        id: id(7),
    };
    let text = r.markup();
    assert!(text.starts_with("<a:"));
    assert_eq!(text.len(), 59);
    assert!(text.len() <= crate::limits::EMOJI_MAX_BYTES);
    assert_eq!(EmojiRef::parse(&text), Some(r));
}

#[test]
fn malformed_references_are_plain_text() {
    let good = id(1).to_b64();
    for bad in [
        format!("<:Upper:{good}>"),
        format!("<:a:{good}>"),
        format!("<b:name:{good}>"),
        "<:name:notanid>".to_owned(),
        format!(":name:{good}"),
    ] {
        assert_eq!(EmojiRef::parse(&bad), None, "{bad}");
    }
}

#[test]
fn references_are_found_in_text_and_unknown_ones_fall_back_to_their_name() {
    let (a, b) = (id(1), id(2));
    let text = format!("hi <:wave:{}> and <a:dance:{}>!", a.to_b64(), b.to_b64());
    let found = find(&text);
    assert_eq!(found.len(), 2);
    assert_eq!(&text[found[0].0.clone()], format!("<:wave:{}>", a.to_b64()));
    let pieces = segments(&text);
    assert!(matches!(pieces[0], Segment::Text("hi ")));
    assert!(matches!(pieces.last(), Some(Segment::Text("!"))));
    let shown = with_fallbacks(&text, |r| r.id == a);
    assert_eq!(shown, format!("hi <:wave:{}> and :dance:!", a.to_b64()));
}

#[test]
fn a_stray_angle_bracket_does_not_hide_a_reference_after_it() {
    let text = format!("a < b <:ok:{}>", id(3).to_b64());
    assert_eq!(find(&text).len(), 1);
}

fn expression(n: u8, name: &str) -> Expression {
    Expression {
        expression_id: id(n),
        kind: ExpressionKind::Emoji,
        name: name.into(),
        animated: false,
        mime: "image/png".into(),
        sha3_256: vec![n; 32],
        size: 10,
        width: 8,
        height: 8,
        description: None,
        tag: None,
        created_at: 1,
    }
}

#[test]
fn the_catalogue_revision_ignores_order_and_follows_every_change() {
    let (a, b) = (expression(1, "one"), expression(2, "two"));
    assert_eq!(rev(&[a.clone(), b.clone()]), rev(&[b.clone(), a.clone()]));
    assert_ne!(rev(std::slice::from_ref(&a)), rev(&[a.clone(), b.clone()]));
    assert_ne!(rev(&[a, b.clone()]), rev(&[expression(1, "uno"), b]));
    assert_ne!(rev(&[]), "");
}
