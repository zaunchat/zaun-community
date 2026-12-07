use super::build::{riff_chunk, vp8l, vp8x, webp};
use crate::expression::{ImageError, inspect, strip};

#[test]
fn a_lossless_webp_gives_its_size() {
    let info = inspect(&webp(&[vp8l(100, 50)]), "image/webp").unwrap();
    assert_eq!((info.width, info.height, info.animated), (100, 50, false));
}

#[test]
fn an_extended_webp_with_the_animation_flag_and_frames_is_animated() {
    let anim = webp(&[
        vp8x(0x02, 320, 200),
        riff_chunk(b"ANIM", &[0; 6]),
        riff_chunk(b"ANMF", &[0; 16]),
    ]);
    let info = inspect(&anim, "image/webp").unwrap();
    assert_eq!((info.width, info.height, info.animated), (320, 200, true));
    let liar = webp(&[vp8x(0x02, 8, 8), vp8l(8, 8)]);
    assert!(matches!(
        inspect(&liar, "image/webp"),
        Err(ImageError::Malformed(_))
    ));
}

#[test]
fn webp_exif_and_xmp_are_metadata_and_strip_removes_them() {
    let tagged = webp(&[
        vp8x(0x08 | 0x04, 8, 8),
        vp8l(8, 8),
        riff_chunk(b"EXIF", b"MM\0*gps"),
        riff_chunk(b"XMP ", b"<x/>"),
    ]);
    assert_eq!(inspect(&tagged, "image/webp"), Err(ImageError::Metadata));
    let clean = strip(&tagged).unwrap();
    assert_eq!(clean, webp(&[vp8x(0, 8, 8), vp8l(8, 8)]));
    assert!(inspect(&clean, "image/webp").is_ok());
}

#[test]
fn a_riff_size_that_is_not_the_file_s_is_malformed() {
    let mut lying = webp(&[vp8l(8, 8)]);
    lying[4..8].copy_from_slice(&9_999u32.to_le_bytes());
    assert!(matches!(
        inspect(&lying, "image/webp"),
        Err(ImageError::Malformed(_))
    ));
    let mut short = webp(&[vp8l(8, 8)]);
    short.pop();
    assert!(matches!(
        inspect(&short, "image/webp"),
        Err(ImageError::Malformed(_))
    ));
}
