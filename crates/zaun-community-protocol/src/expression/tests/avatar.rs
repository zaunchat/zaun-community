use super::build::{gif, jpeg, png, riff_chunk, vp8l, vp8x, webp};
use crate::avatar::{
    ANIMATED_BYTES_MAX, Declared, Refusal, STILL_BYTES_MAX, check, check_declared,
};
use crate::expression::ImageError;

fn still(mime: &str, side: u32) -> Declared<'_> {
    Declared {
        mime,
        width: side,
        height: side,
        animated: false,
    }
}

fn animated(mime: &str, side: u32) -> Declared<'_> {
    Declared {
        animated: true,
        ..still(mime, side)
    }
}

fn animated_webp(side: u32) -> Vec<u8> {
    webp(&[
        vp8x(0x02, side, side),
        riff_chunk(b"ANIM", &[0; 6]),
        riff_chunk(b"ANMF", &[0; 16]),
    ])
}

#[test]
fn still_avatars_are_square_webp_png_or_jpeg_of_64_to_512_pixels() {
    assert!(check(&png(64, 64, &[]), still("image/png", 64)).is_ok());
    assert!(check(&webp(&[vp8l(512, 512)]), still("image/webp", 512)).is_ok());
    assert!(check(&jpeg(128, 128, &[]), still("image/jpeg", 128)).is_ok());
    assert_eq!(check_declared(still("image/gif", 64)), Err("mime"));
    assert_eq!(check_declared(still("image/svg+xml", 64)), Err("mime"));
    assert_eq!(check_declared(still("image/png", 63)), Err("width"));
    assert_eq!(check_declared(still("image/png", 513)), Err("width"));
    let wide = Declared {
        height: 100,
        ..still("image/png", 128)
    };
    assert_eq!(check_declared(wide), Err("height"));
}

#[test]
fn animated_avatars_are_square_webp_or_gif_of_at_most_256_pixels() {
    let g = gif(256, 256, 3, &[]);
    assert!(check(&g, animated("image/gif", 256)).is_ok());
    assert!(check(&animated_webp(96), animated("image/webp", 96)).is_ok());
    assert_eq!(check_declared(animated("image/png", 64)), Err("mime"));
    assert_eq!(check_declared(animated("image/jpeg", 64)), Err("mime"));
    assert_eq!(check_declared(animated("image/gif", 257)), Err("width"));
}

#[test]
fn the_header_must_agree_with_the_declared_flag_and_size() {
    // An APNG is animated: not a still avatar, and PNG is no animated format.
    let apng = png(64, 64, &[(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0])]);
    assert_eq!(
        check(&apng, still("image/png", 64)),
        Err(Refusal::Declared("animated"))
    );
    // A one-frame GIF is not animated.
    assert_eq!(
        check(&gif(64, 64, 1, &[]), animated("image/gif", 64)),
        Err(Refusal::Declared("animated"))
    );
    assert_eq!(
        check(&png(64, 64, &[]), still("image/png", 128)),
        Err(Refusal::Declared("width"))
    );
    assert_eq!(
        check(&png(128, 64, &[]), still("image/png", 128)),
        Err(Refusal::Declared("height"))
    );
    assert_eq!(
        check(&jpeg(64, 64, &[]), still("image/png", 64)),
        Err(Refusal::Image(ImageError::Mismatch))
    );
    assert_eq!(
        check(
            &jpeg(64, 64, &[(0xe1, b"Exif\0\0")]),
            still("image/jpeg", 64)
        ),
        Err(Refusal::Image(ImageError::Metadata))
    );
}

#[test]
fn each_kind_has_its_byte_cap() {
    let mut fill = vec![0u8; usize::try_from(STILL_BYTES_MAX).unwrap()];
    fill.extend(png(64, 64, &[]));
    assert_eq!(
        check(&fill, still("image/png", 64)),
        Err(Refusal::TooLarge(STILL_BYTES_MAX))
    );
    let big = vec![0u8; usize::try_from(ANIMATED_BYTES_MAX).unwrap() + 1];
    assert_eq!(
        check(&big, animated("image/gif", 64)),
        Err(Refusal::TooLarge(ANIMATED_BYTES_MAX))
    );
}
