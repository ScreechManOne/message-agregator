//! Thumbnails made in Rust: used when the server cannot make one (encrypted media, bridges
//! that serve no thumbnails) and to keep chat previews small.

use std::io::Cursor;

use image::{ImageFormat, ImageReader, imageops::FilterType};

/// A finished thumbnail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    /// Encoded bytes.
    pub bytes: Vec<u8>,
    /// MIME type of `bytes`.
    pub mime: &'static str,
}

/// Why no thumbnail could be made.
#[derive(Debug, thiserror::Error)]
pub enum ThumbError {
    /// The bytes are not an image the core can decode.
    #[error("not a decodable image")]
    NotAnImage,
    /// Encoding the result failed.
    #[error("cannot encode the thumbnail: {0}")]
    Encode(String),
}

/// Whether `bytes` look like an image the core can decode.
pub fn is_image(bytes: &[u8]) -> bool {
    image::guess_format(bytes).is_ok()
}

/// MIME type of the image in `bytes`, if it is one.
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    image::guess_format(bytes).ok().map(|f| f.to_mime_type())
}

/// Scales the image to fit into `width` x `height` (keeping the aspect ratio, never
/// enlarging). Pictures with transparency stay PNG, the rest become JPEG.
pub fn make_thumbnail(bytes: &[u8], width: u32, height: u32) -> Result<Thumb, ThumbError> {
    let img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ThumbError::NotAnImage)?
        .decode()
        .map_err(|_| ThumbError::NotAnImage)?;
    let img = if img.width() > width || img.height() > height {
        img.resize(width.max(1), height.max(1), FilterType::Triangle)
    } else {
        img
    };
    let (format, mime) = if img.color().has_alpha() {
        (ImageFormat::Png, "image/png")
    } else {
        (ImageFormat::Jpeg, "image/jpeg")
    };
    let mut out = Cursor::new(Vec::new());
    let result = if format == ImageFormat::Jpeg {
        image::DynamicImage::ImageRgb8(img.to_rgb8()).write_to(&mut out, format)
    } else {
        img.write_to(&mut out, format)
    };
    result.map_err(|e| ThumbError::Encode(e.to_string()))?;
    Ok(Thumb {
        bytes: out.into_inner(),
        mime,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgb, RgbImage, Rgba, RgbaImage};

    fn encode(img: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn scales_down_and_keeps_ratio() {
        let src = encode(
            DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 200, Rgb([68, 187, 164]))),
            ImageFormat::Png,
        );
        let thumb = make_thumbnail(&src, 100, 100).unwrap();
        assert_eq!(thumb.mime, "image/jpeg");
        let back = image::load_from_memory(&thumb.bytes).unwrap();
        assert_eq!((back.width(), back.height()), (100, 50));
    }

    #[test]
    fn never_enlarges_and_keeps_alpha_as_png() {
        let src = encode(
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(20, 10, Rgba([1, 2, 3, 40]))),
            ImageFormat::Png,
        );
        let thumb = make_thumbnail(&src, 320, 320).unwrap();
        assert_eq!(thumb.mime, "image/png");
        let back = image::load_from_memory(&thumb.bytes).unwrap();
        assert_eq!((back.width(), back.height()), (20, 10));
    }

    #[test]
    fn rejects_non_images() {
        assert!(matches!(
            make_thumbnail(b"not an image", 10, 10),
            Err(ThumbError::NotAnImage)
        ));
        assert!(!is_image(b"RIFF....WAVE"));
    }
}
