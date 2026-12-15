use super::build::{gif, jpeg, png, vp8l, webp};
use crate::avatar::{Declared, Refusal};
use crate::banner::{STILL_BYTES_MAX, check, check_declared};
use crate::expression::ImageError;

fn still(mime: &str, width: u32, height: u32) -> Declared<'_> {
    Declared {
        mime,
        width,
        height,
        animated: false,
    }
}

#[test]
fn still_banners_are_three_to_one_webp_png_or_jpeg_300_to_1500_wide() {
    assert!(check(&png(1500, 500, &[]), still("image/png", 1500, 500)).is_ok());
    assert!(check(&webp(&[vp8l(300, 100)]), still("image/webp", 300, 100)).is_ok());
    assert!(check(&jpeg(960, 320, &[]), still("image/jpeg", 960, 320)).is_ok());
    assert_eq!(check_declared(still("image/gif", 900, 300)), Err("mime"));
    assert_eq!(check_declared(still("image/png", 297, 99)), Err("width"));
    assert_eq!(check_declared(still("image/png", 1503, 501)), Err("width"));
    assert_eq!(check_declared(still("image/png", 1000, 333)), Err("width"));
    assert_eq!(check_declared(still("image/png", 900, 301)), Err("height"));
    assert_eq!(check_declared(still("image/png", 900, 900)), Err("height"));
}

#[test]
fn animated_banners_are_webp_or_gif_at_most_960_wide() {
    let d = Declared {
        animated: true,
        ..still("image/gif", 960, 320)
    };
    assert!(check(&gif(960, 320, 3, &[]), d).is_ok());
    let wide = Declared {
        width: 963,
        height: 321,
        ..d
    };
    assert_eq!(check_declared(wide), Err("width"));
    let png = Declared {
        mime: "image/png",
        ..d
    };
    assert_eq!(check_declared(png), Err("mime"));
}

#[test]
fn the_header_and_the_byte_cap_decide() {
    assert_eq!(
        check(&png(900, 300, &[]), still("image/png", 1500, 500)),
        Err(Refusal::Declared("width"))
    );
    assert_eq!(
        check(&webp(&[vp8l(900, 300)]), still("image/png", 900, 300)),
        Err(Refusal::Image(ImageError::Mismatch))
    );
    let heavy = vec![0; usize::try_from(STILL_BYTES_MAX).unwrap() + 1];
    assert_eq!(
        check(&heavy, still("image/png", 900, 300)),
        Err(Refusal::TooLarge(STILL_BYTES_MAX))
    );
}
