use super::*;
use crate::command::object::MediaHints;
use crate::limits::{ATTACHMENT_DESCRIPTION_MAX, ATTACHMENT_SIZE_MAX};

fn upload() -> Upload {
    Upload {
        name: "cat.png".into(),
        size: 10,
        mime: "image/png".into(),
        sha3_256: vec![0; 32],
        keep: false,
        file: Some(SenderFile {
            description: "party: sender\n".into(),
            expires_at: Some(1_000),
        }),
        media: MediaHints::default(),
    }
}

#[test]
fn a_plain_upload_is_valid() {
    assert!(upload().validate().is_ok());
}

#[test]
fn names_with_paths_or_controls_are_refused() {
    for name in ["", "a/b", "a\\b", "..", ".", "x\ny", "\u{7f}"] {
        let u = Upload {
            name: name.into(),
            ..upload()
        };
        assert!(u.validate().is_err(), "{name:?}");
    }
}

#[test]
fn size_hash_and_mime_are_checked() {
    let big = Upload {
        size: ATTACHMENT_SIZE_MAX + 1,
        ..upload()
    };
    assert!(big.validate().is_err());
    let empty = Upload {
        size: 0,
        ..upload()
    };
    assert!(empty.validate().is_err());
    let short = Upload {
        sha3_256: vec![0; 31],
        ..upload()
    };
    assert!(short.validate().is_err());
    for mime in ["image", "image/", "/png", "image/png; q=1", "ima ge/png"] {
        let u = Upload {
            mime: mime.into(),
            ..upload()
        };
        assert!(u.validate().is_err(), "{mime:?}");
    }
    let ok = Upload {
        mime: "application/vnd.oasis.opendocument.text".into(),
        ..upload()
    };
    assert!(ok.validate().is_ok());
}

#[test]
fn a_relay_upload_carries_its_description_and_a_kept_one_does_not() {
    let kept = Upload {
        keep: true,
        file: None,
        ..upload()
    };
    assert!(kept.validate().is_ok());
    let both = Upload {
        keep: true,
        ..upload()
    };
    assert_eq!(both.validate().unwrap_err().field(), Some("file"));
    let neither = Upload {
        file: None,
        ..upload()
    };
    assert_eq!(neither.validate().unwrap_err().field(), Some("file"));
    let long = Upload {
        file: Some(SenderFile {
            description: "a".repeat(ATTACHMENT_DESCRIPTION_MAX + 1),
            expires_at: None,
        }),
        ..upload()
    };
    assert_eq!(
        long.validate().unwrap_err().field(),
        Some("file.description")
    );
}

#[test]
fn keep_defaults_to_false_and_the_description_is_never_printed() {
    let json = r#"{"name":"a","size":1,"mime":"a/b","sha3_256":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","file":{"description":"secret-keys"}}"#;
    let u: Upload = serde_json::from_str(json).unwrap();
    assert!(!u.keep);
    assert!(u.validate().is_ok());
    assert!(!format!("{u:?}").contains("secret-keys"));
    let back = serde_json::to_value(&u).unwrap();
    assert!(back.get("keep").is_none(), "false is left out");
}

#[test]
fn captions_round_trip_and_reject_others() {
    let id = AttachmentId::random().unwrap();
    assert_eq!(parse_caption(&caption(id)), Some(id));
    assert_eq!(parse_caption("hello"), None);
    assert_eq!(parse_caption("zaun-attachment:not-an-id"), None);
}

#[test]
fn media_hints_are_bounded_and_round_trip() {
    let hinted = |media: MediaHints| Upload { media, ..upload() };
    let ok = MediaHints {
        width: Some(16_384),
        height: Some(1),
        duration_ms: Some(90_000),
        preview: Some(vec![7; 64]),
    };
    assert!(hinted(ok.clone()).validate().is_ok());
    let json = serde_json::to_value(hinted(ok.clone())).unwrap();
    assert_eq!(json["width"], 16_384);
    assert_eq!(json["preview"], crate::b64::encode(&[7; 64]));
    let back: Upload = serde_json::from_value(json).unwrap();
    assert_eq!(back.media, ok);
    let refused = [
        (
            MediaHints {
                width: Some(16_385),
                height: Some(1),
                ..MediaHints::default()
            },
            "width",
        ),
        (
            MediaHints {
                width: Some(0),
                height: Some(1),
                ..MediaHints::default()
            },
            "width",
        ),
        (
            MediaHints {
                width: Some(10),
                ..MediaHints::default()
            },
            "height",
        ),
        (
            MediaHints {
                preview: Some(vec![0; 65]),
                ..MediaHints::default()
            },
            "preview",
        ),
        (
            MediaHints {
                preview: Some(Vec::new()),
                ..MediaHints::default()
            },
            "preview",
        ),
    ];
    for (media, field) in refused {
        let err = hinted(media).validate().unwrap_err();
        assert!(
            matches!(err, crate::command::BodyError::BadRequest { .. }),
            "{field}"
        );
        assert_eq!(err.field(), Some(field));
    }
}
