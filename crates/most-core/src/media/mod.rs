//! Media for the interface: download, decryption, thumbnails and the disk cache.
//!
//! The interface never touches bytes. It asks the core for a file ([`crate::api::CoreApi::get_media`])
//! and gets a path on disk that the webview plays or shows directly, which also lets
//! `<video>` seek. Everything else (which source to use, thumbnails, eviction) happens here.

pub mod cache;
pub mod thumb;

use matrix_sdk::Client;
use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings};
use matrix_sdk::ruma::OwnedMxcUri;
use matrix_sdk::ruma::UInt;
use matrix_sdk::ruma::events::room::MediaSource;
use most_types::MediaId;

use crate::api::{CoreError, CoreErrorCode, CoreResult, MediaFile, MediaVariant};
pub use cache::MediaCache;

/// Largest thumbnail side the interface may ask for.
pub const MAX_THUMB_SIDE: u32 = 1280;

/// Where the bytes of a media id come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A plain Matrix content URI.
    Plain(String),
    /// An encrypted file: the JSON of the event's `file` object (URL, key, IV, hashes).
    Encrypted(String),
}

/// Reads a [`MediaId`] made by the timeline mapper.
pub fn parse_source(id: &MediaId) -> CoreResult<Source> {
    let raw = id.as_str();
    if let Some(json) = raw.strip_prefix("enc:") {
        Ok(Source::Encrypted(json.to_owned()))
    } else if raw.starts_with("mxc://") {
        Ok(Source::Plain(raw.to_owned()))
    } else {
        Err(CoreError::new(
            CoreErrorCode::InvalidInput,
            "the media id is not a Matrix content URI",
        ))
    }
}

/// File extension for a MIME type.
pub fn extension(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/aac" => "m4a",
        "audio/wav" | "audio/x-wav" => "wav",
        "audio/flac" => "flac",
        other => mime_guess::get_mime_extensions_str(other)
            .and_then(|e| e.last().copied())
            .unwrap_or("bin"),
    }
}

fn network(err: impl std::fmt::Display) -> CoreError {
    CoreError::new(CoreErrorCode::Network, err.to_string())
}

fn internal(err: impl std::fmt::Display) -> CoreError {
    CoreError::new(CoreErrorCode::Internal, err.to_string())
}

fn to_source(source: &Source) -> CoreResult<MediaSource> {
    match source {
        Source::Plain(uri) => Ok(MediaSource::Plain(OwnedMxcUri::from(uri.as_str()))),
        Source::Encrypted(json) => serde_json::from_str(json)
            .map(|file| MediaSource::Encrypted(Box::new(file)))
            .map_err(|e| CoreError::new(CoreErrorCode::InvalidInput, e.to_string())),
    }
}

fn clamp_side(side: u32) -> u32 {
    side.clamp(16, MAX_THUMB_SIDE)
}

/// Returns the file for `media`, downloading (and decrypting) it on the first request.
pub async fn fetch(
    client: &Client,
    cache: &MediaCache,
    media: &MediaId,
    variant: MediaVariant,
    mime: &str,
) -> CoreResult<MediaFile> {
    let source = parse_source(media)?;
    match variant {
        MediaVariant::Original => {
            let name = MediaCache::file_name(media.as_str(), "orig", extension(mime));
            if let Some(path) = cache.lookup(&name) {
                return media_file(path, mime);
            }
            let bytes = download(client, &source, MediaFormat::File).await?;
            let mime = if mime.is_empty() || mime == "application/octet-stream" {
                thumb::sniff_mime(&bytes).unwrap_or(mime)
            } else {
                mime
            };
            let name = MediaCache::file_name(media.as_str(), "orig", extension(mime));
            let path = cache.store(&name, &bytes).map_err(internal)?;
            media_file(path, mime)
        }
        MediaVariant::Thumbnail { width, height } => {
            let (w, h) = (clamp_side(width), clamp_side(height));
            let tag = format!("t{w}x{h}");
            for ext in ["jpg", "png"] {
                if let Some(path) = cache.lookup(&MediaCache::file_name(media.as_str(), &tag, ext))
                {
                    return media_file(
                        path,
                        if ext == "png" {
                            "image/png"
                        } else {
                            "image/jpeg"
                        },
                    );
                }
            }
            let made = thumbnail_bytes(client, &source, w, h).await?;
            let name = MediaCache::file_name(media.as_str(), &tag, extension(made.mime));
            let path = cache.store(&name, &made.bytes).map_err(internal)?;
            media_file(path, made.mime)
        }
    }
}

/// Thumbnail from the server when it can make one, otherwise made here from the original.
async fn thumbnail_bytes(
    client: &Client,
    source: &Source,
    w: u32,
    h: u32,
) -> CoreResult<thumb::Thumb> {
    // The server cannot scale what it cannot read, so encrypted media always go the local way.
    if let Source::Plain(_) = source {
        let settings = MediaThumbnailSettings::new(UInt::from(w), UInt::from(h));
        if let Ok(bytes) = download(client, source, MediaFormat::Thumbnail(settings)).await
            && let Some(mime) = thumb::sniff_mime(&bytes)
        {
            return Ok(thumb::Thumb { bytes, mime });
        }
    }
    let original = download(client, source, MediaFormat::File).await?;
    thumb::make_thumbnail(&original, w, h)
        .map_err(|e| CoreError::new(CoreErrorCode::Unsupported, e.to_string()))
}

async fn download(client: &Client, source: &Source, format: MediaFormat) -> CoreResult<Vec<u8>> {
    let request = MediaRequestParameters {
        source: to_source(source)?,
        format,
    };
    // The SDK's own store would keep a second copy; this cache is the one that counts.
    client
        .media()
        .get_media_content(&request, false)
        .await
        .map_err(network)
}

fn media_file(path: std::path::PathBuf, mime: &str) -> CoreResult<MediaFile> {
    let size = std::fs::metadata(&path).map_err(internal)?.len();
    Ok(MediaFile {
        path: path.to_string_lossy().into_owned(),
        mime: mime.to_owned(),
        size_bytes: size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_are_told_apart() {
        assert_eq!(
            parse_source(&MediaId::new("mxc://e/x")).unwrap(),
            Source::Plain("mxc://e/x".into())
        );
        assert!(matches!(
            parse_source(&MediaId::new("enc:{}")).unwrap(),
            Source::Encrypted(_)
        ));
        assert_eq!(
            parse_source(&MediaId::new("https://x/y")).unwrap_err().code,
            CoreErrorCode::InvalidInput
        );
    }

    #[test]
    fn extensions() {
        assert_eq!(extension("image/jpeg"), "jpg");
        assert_eq!(extension("video/mp4; codecs=avc1"), "mp4");
        assert_eq!(extension("audio/ogg"), "ogg");
        assert_eq!(extension("application/x-unknown-thing"), "bin");
    }
}
