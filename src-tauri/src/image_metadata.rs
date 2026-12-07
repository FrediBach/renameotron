//! Embedded photo metadata, matching what the web build reads with exifr.

use chrono::{Local, TimeZone};
use exif::{In, Reader, Tag, Value};
use serde::Serialize;
use std::{fs::File, io::BufReader, path::Path};

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct ImageMetadata {
    /// DateTimeOriginal in milliseconds, read as local time like JavaScript's Date.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "tif", "tiff", "heic", "heif", "avif", "png"];

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
}

/// Missing, unsupported, or damaged metadata yields empty fields, never an error.
pub fn read(path: &Path) -> ImageMetadata {
    let Some(ext) = extension(path).filter(|ext| IMAGE_EXTENSIONS.contains(&ext.as_str())) else {
        return ImageMetadata::default();
    };
    let exif = File::open(path).ok().and_then(|file| {
        Reader::new()
            .read_from_container(&mut BufReader::new(file))
            .ok()
    });
    let mut metadata = ImageMetadata::default();
    if let Some(exif) = &exif {
        let field = |tag| exif.get_field(tag, In::PRIMARY).map(|field| &field.value);
        metadata.taken = field(Tag::DateTimeOriginal).and_then(local_timestamp);
        metadata.camera = field(Tag::Model)
            .and_then(ascii)
            .filter(|model| !model.is_empty());
        metadata.width = field(Tag::PixelXDimension)
            .or(field(Tag::ImageWidth))
            .and_then(positive);
        metadata.height = field(Tag::PixelYDimension)
            .or(field(Tag::ImageLength))
            .and_then(positive);
    }
    // exifr reads PNG dimensions from the IHDR header; other formats rely on EXIF.
    if ext == "png"
        && (metadata.width.is_none() || metadata.height.is_none())
        && let Ok(size) = imagesize::size(path)
    {
        metadata.width = metadata
            .width
            .or(u32::try_from(size.width).ok().filter(|w| *w > 0));
        metadata.height = metadata
            .height
            .or(u32::try_from(size.height).ok().filter(|h| *h > 0));
    }
    metadata
}

fn ascii(value: &Value) -> Option<String> {
    let Value::Ascii(parts) = value else {
        return None;
    };
    let text = String::from_utf8_lossy(parts.first()?);
    Some(text.trim_end_matches('\0').trim().to_owned())
}

fn positive(value: &Value) -> Option<u32> {
    value.get_uint(0).filter(|value| *value > 0)
}

fn local_timestamp(value: &Value) -> Option<i64> {
    let Value::Ascii(parts) = value else {
        return None;
    };
    let date = exif::DateTime::from_ascii(parts.first()?).ok()?;
    Local
        .with_ymd_and_hms(
            date.year.into(),
            date.month.into(),
            date.day.into(),
            date.hour.into(),
            date.minute.into(),
            date.second.into(),
        )
        .earliest()
        .map(|time| time.timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_files_that_are_not_supported_images() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "not an image").unwrap();
        assert_eq!(read(&path), ImageMetadata::default());
    }

    #[test]
    fn treats_damaged_images_as_missing_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.JPG");
        std::fs::write(&path, [0xff, 0xd8, 0xff, 0xe1, 0, 4, 0, 0]).unwrap();
        assert_eq!(read(&path), ImageMetadata::default());
    }

    #[test]
    fn reads_png_dimensions_from_the_header() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pixel.png");
        let png: &[u8] = &[
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0,
            0, 0, 3, 0, 0, 0, 2, 8, 4, 0, 0, 0, 0x8a, 0x3c, 0x5e, 0x2f,
        ];
        File::create(&path).unwrap().write_all(png).unwrap();
        assert_eq!(
            read(&path),
            ImageMetadata {
                width: Some(3),
                height: Some(2),
                ..Default::default()
            }
        );
    }
}
