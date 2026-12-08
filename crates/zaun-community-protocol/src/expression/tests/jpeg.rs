use super::build::{jpeg, png};
use crate::expression::{EXPRESSION_FORMATS, Format, ImageError, inspect, inspect_as, strip};

const ANY: &[Format] = &[Format::Png, Format::Gif, Format::Webp, Format::Jpeg];

#[test]
fn a_jpeg_frame_gives_its_size_and_is_never_animated() {
    let info = inspect_as(&jpeg(200, 100, &[]), "image/jpeg", ANY).unwrap();
    assert_eq!(
        (info.format, info.width, info.height, info.animated),
        (Format::Jpeg, 200, 100, false)
    );
    // An ICC profile and Adobe's segment are part of the picture.
    let colour = jpeg(
        8,
        8,
        &[(0xe2, b"ICC_PROFILE\0\x01\x01"), (0xee, b"Adobe\0")],
    );
    assert!(inspect_as(&colour, "image/jpeg", ANY).is_ok());
}

#[test]
fn expressions_take_no_jpeg() {
    assert!(!EXPRESSION_FORMATS.contains(&Format::Jpeg));
    assert_eq!(
        inspect(&jpeg(8, 8, &[]), "image/jpeg"),
        Err(ImageError::Unsupported)
    );
    assert_eq!(
        inspect(&jpeg(8, 8, &[]), "image/png"),
        Err(ImageError::Unsupported)
    );
    assert_eq!(
        inspect_as(&png(8, 8, &[]), "image/jpeg", ANY),
        Err(ImageError::Mismatch)
    );
}

#[test]
fn exif_xmp_and_comments_are_metadata_and_strip_removes_them() {
    let tagged = jpeg(
        8,
        8,
        &[
            (0xe1, b"Exif\0\0MM\0*gps"),
            (0xe1, b"http://ns.adobe.com/xap/1.0/\0<x/>"),
            (0xfe, b"hi"),
        ],
    );
    assert_eq!(
        inspect_as(&tagged, "image/jpeg", ANY),
        Err(ImageError::Metadata)
    );
    let clean = strip(&tagged).unwrap();
    assert_eq!(clean, jpeg(8, 8, &[]));
    assert!(inspect_as(&clean, "image/jpeg", ANY).is_ok());
}

#[test]
fn a_cut_or_padded_jpeg_is_malformed() {
    let whole = jpeg(8, 8, &[]);
    let mut cut = whole.clone();
    cut.truncate(cut.len() - 2);
    assert!(matches!(
        inspect_as(&cut, "image/jpeg", ANY),
        Err(ImageError::Malformed(_))
    ));
    let mut padded = whole.clone();
    padded.push(0);
    assert!(matches!(
        inspect_as(&padded, "image/jpeg", ANY),
        Err(ImageError::Malformed(_))
    ));
    // A segment length past the end.
    let mut long = whole;
    long[5] = 0xff;
    assert!(matches!(
        inspect_as(&long, "image/jpeg", ANY),
        Err(ImageError::Malformed(_))
    ));
}
