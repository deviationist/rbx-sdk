//! Generated images for the artwork tests, encoded in memory with upstream's
//! `image` crate (the decoders and encoders it builds): a gradient, so a
//! crop or a resize shows in the pixels.

use image::{ImageFormat, Rgb, RgbImage};

fn gradient(width: u32, height: u32) -> RgbImage {
    RgbImage::from_fn(width, height, |x, y| {
        Rgb([
            (x * 255 / width.max(1)) as u8,
            (y * 255 / height.max(1)) as u8,
            ((x + y) % 256) as u8,
        ])
    })
}

fn encode(width: u32, height: u32, format: ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    // Encoding an in-memory RGB image into a Vec fails only on a bug.
    gradient(width, height)
        .write_to(&mut out, format)
        .unwrap_or_else(|e| unreachable!("encoding a {format:?}: {e}"));
    out.into_inner()
}

/// A `width`×`height` PNG that decodes.
#[must_use]
pub fn png_image(width: u32, height: u32) -> Vec<u8> {
    encode(width, height, ImageFormat::Png)
}

/// A `width`×`height` JPEG that decodes.
#[must_use]
pub fn jpeg_image(width: u32, height: u32) -> Vec<u8> {
    encode(width, height, ImageFormat::Jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_images_decode_at_their_size() {
        for (bytes, format) in [
            (png_image(300, 100), ImageFormat::Png),
            (jpeg_image(300, 100), ImageFormat::Jpeg),
        ] {
            assert_eq!(image::guess_format(&bytes).unwrap(), format);
            let decoded = image::load_from_memory(&bytes).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (300, 100));
        }
    }
}
