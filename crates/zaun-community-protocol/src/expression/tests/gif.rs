use super::build::gif;
use crate::expression::{ImageError, inspect, strip};

#[test]
fn a_gif_gives_its_screen_and_two_frames_are_animated() {
    let still = inspect(&gif(40, 30, 1, &[]), "image/gif").unwrap();
    assert_eq!((still.width, still.height, still.animated), (40, 30, false));
    let looping = gif(40, 30, 2, &[(0xff, b"NETSCAPE2.0")]);
    assert!(inspect(&looping, "image/gif").unwrap().animated);
}

#[test]
fn a_gif_comment_is_metadata_and_strip_removes_it() {
    let commented = gif(8, 8, 2, &[(0xfe, b"made by me"), (0xff, b"XMP DataXMP")]);
    assert_eq!(inspect(&commented, "image/gif"), Err(ImageError::Metadata));
    let clean = strip(&commented).unwrap();
    assert_eq!(clean, gif(8, 8, 2, &[]));
    assert!(inspect(&clean, "image/gif").unwrap().animated);
}

#[test]
fn a_gif_frame_outside_its_screen_or_bytes_after_the_trailer_are_malformed() {
    let mut wide = gif(8, 8, 1, &[]);
    // The frame's width (after the descriptor's left and top) says 9.
    let at = wide.iter().position(|b| *b == 0x2c).unwrap() + 5;
    wide[at] = 9;
    assert!(matches!(
        inspect(&wide, "image/gif"),
        Err(ImageError::Malformed(_))
    ));
    let mut trailing = gif(8, 8, 1, &[]);
    trailing.push(0);
    assert!(matches!(
        inspect(&trailing, "image/gif"),
        Err(ImageError::Malformed(_))
    ));
}

#[test]
fn a_gif_with_no_image_is_malformed() {
    assert!(matches!(
        inspect(&gif(8, 8, 0, &[]), "image/gif"),
        Err(ImageError::Malformed(_))
    ));
}
