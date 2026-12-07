use super::build::{chunk, png};
use crate::command::object::ExpressionKind;
use crate::expression::{ImageError, Refusal, check_image, inspect, strip};

#[test]
fn a_png_header_gives_its_size_and_a_still_png_is_not_animated() {
    let info = inspect(&png(64, 32, &[]), "image/png").unwrap();
    assert_eq!((info.width, info.height, info.animated), (64, 32, false));
}

#[test]
fn an_actl_chunk_before_the_image_data_makes_an_animated_png() {
    let apng = png(16, 16, &[(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0])]);
    assert!(inspect(&apng, "image/apng").unwrap().animated);
    assert!(inspect(&apng, "image/png").unwrap().animated);
}

#[test]
fn a_png_declared_as_another_type_is_refused() {
    assert_eq!(
        inspect(&png(8, 8, &[]), "image/gif"),
        Err(ImageError::Mismatch)
    );
    assert_eq!(
        inspect(&png(8, 8, &[]), "image/jpeg"),
        Err(ImageError::Unsupported)
    );
    assert_eq!(
        inspect(b"\xff\xd8\xff\xe0", "image/png"),
        Err(ImageError::Unsupported)
    );
}

#[test]
fn a_png_with_text_or_exif_is_refused_until_stripped() {
    let tagged = png(8, 8, &[(b"tEXt", b"Author\0me"), (b"eXIf", b"MM\0*")]);
    assert_eq!(inspect(&tagged, "image/png"), Err(ImageError::Metadata));
    let clean = strip(&tagged).unwrap();
    assert_eq!(clean, png(8, 8, &[]));
    assert!(inspect(&clean, "image/png").is_ok());
}

#[test]
fn a_png_chunk_lying_about_its_length_is_malformed() {
    let mut lying = png(8, 8, &[]);
    // IDAT says it is 4 000 bytes long; the file ends long before.
    let idat = lying.windows(4).position(|w| w == b"IDAT").unwrap() - 4;
    lying[idat..idat + 4].copy_from_slice(&4_000u32.to_be_bytes());
    assert!(matches!(
        inspect(&lying, "image/png"),
        Err(ImageError::Malformed(_))
    ));
}

#[test]
fn a_png_must_start_with_ihdr_and_end_at_iend() {
    let mut late = b"\x89PNG\r\n\x1a\n".to_vec();
    late.extend(chunk(b"IDAT", &[1]));
    late.extend(chunk(b"IEND", &[]));
    assert!(matches!(
        inspect(&late, "image/png"),
        Err(ImageError::Malformed(_))
    ));
    let mut trailing = png(8, 8, &[]);
    trailing.extend_from_slice(b"hidden payload");
    assert!(matches!(
        inspect(&trailing, "image/png"),
        Err(ImageError::Malformed(_))
    ));
}

#[test]
fn a_png_header_claiming_a_huge_canvas_is_too_wide_for_an_emoji() {
    let huge = png(4096, 4096, &[]);
    assert_eq!(
        check_image(ExpressionKind::Emoji, &huge, "image/png"),
        Err(Refusal::TooWide(128))
    );
    let sticker_sized = png(320, 320, &[]);
    assert!(check_image(ExpressionKind::Sticker, &sticker_sized, "image/png").is_ok());
    assert!(check_image(ExpressionKind::Emoji, &sticker_sized, "image/png").is_err());
}

#[test]
fn an_image_over_the_kind_s_byte_cap_is_too_large() {
    let big = png(8, 8, &[(b"pHYs", &vec![0; 70_000])]);
    assert_eq!(
        check_image(ExpressionKind::Emoji, &big, "image/png"),
        Err(Refusal::TooLarge(65_536))
    );
    assert!(check_image(ExpressionKind::Sticker, &big, "image/png").is_ok());
}
