//! Media input limits for the front door.
//!
//! The gateway does not fetch media: adapters pass a URL or an inline payload
//! to the provider. These checks still matter because an inline payload written
//! with `store: true` would land in `redb`, and a private URL would leak the
//! gateway's network topology to a provider.

use std::net::IpAddr;

use respondi_ir::{Item, Part};

use crate::error::ApiError;

/// The media constraints applied to one request.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MediaLimits {
    /// The most media parts one request may contain. Zero disables the check.
    pub max_parts: usize,
    /// The largest inline payload `store: true` may persist, in bytes. Zero
    /// rejects every inline payload when storing.
    pub store_max_inline_bytes: u64,
}

/// Validate every media part in a resolved request input.
pub(crate) fn validate(items: &[Item], limits: MediaLimits, store: bool) -> Result<(), ApiError> {
    let store_limit = store.then_some(limits.store_max_inline_bytes);
    let mut count = 0usize;

    for item in items {
        let parts = match item {
            Item::Message(message) => &message.parts,
            Item::ToolOutput(output) => &output.parts,
            _ => continue,
        };
        for part in parts {
            match part {
                Part::Image { url, .. } | Part::Video { url } => {
                    count = count.saturating_add(1);
                    validate_url(url, store_limit)?;
                }
                Part::File {
                    filename,
                    file_data,
                    file_url,
                } => {
                    count = count.saturating_add(1);
                    if let Some(url) = file_url {
                        validate_url(url, store_limit)?;
                    }
                    if let Some(data) = file_data {
                        validate_inline_file(filename.as_deref(), data, store_limit)?;
                    }
                }
                Part::Text(_)
                | Part::Refusal(_)
                | Part::ReasoningText(_)
                | Part::SummaryText(_) => {}
            }
        }
    }

    if limits.max_parts > 0 && count > limits.max_parts {
        return Err(ApiError::invalid(
            Some("input"),
            format!(
                "the request contains {count} media parts; the limit is {}",
                limits.max_parts
            ),
        ));
    }

    Ok(())
}

fn validate_url(url: &str, store_limit: Option<u64>) -> Result<(), ApiError> {
    if url.trim().is_empty() {
        return Err(ApiError::invalid(Some("input"), "a media URL is empty"));
    }

    if let Some((mime, data)) = split_data_url(url) {
        validate_magic(mime, data)?;
        if let Some(limit) = store_limit {
            ensure_store_size(data, limit)?;
        }
        return Ok(());
    }

    let Some((scheme, rest)) = url.split_once("://") else {
        return Err(ApiError::invalid(
            Some("input"),
            "media URLs must be HTTPS, a data URL, or a supported provider URI",
        ));
    };

    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => validate_public_host(rest),
        // Gemini accepts Cloud Storage objects. The gateway never resolves it.
        "gs" => Ok(()),
        other => Err(ApiError::invalid(
            Some("input"),
            format!("unsupported media URL scheme {other:?}"),
        )),
    }
}

fn validate_inline_file(
    filename: Option<&str>,
    value: &str,
    store_limit: Option<u64>,
) -> Result<(), ApiError> {
    if let Some((mime, data)) = split_data_url(value) {
        validate_magic(mime, data)?;
        if let Some(limit) = store_limit {
            ensure_store_size(data, limit)?;
        }
        return Ok(());
    }

    if let Some(mime) = filename.and_then(media_type_from_filename) {
        validate_magic(mime, value)?;
    }
    if let Some(limit) = store_limit {
        ensure_store_size(value, limit)?;
    }
    Ok(())
}

fn split_data_url(value: &str) -> Option<(&str, &str)> {
    let rest = value.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.split(';').next().unwrap_or_default();
    Some((mime, data))
}

fn ensure_store_size(data: &str, limit: u64) -> Result<(), ApiError> {
    let bytes = base64_decoded_len(data) as u64;
    if limit == 0 {
        return Err(ApiError::invalid(
            Some("input"),
            "store: true cannot persist inline media; send an HTTPS URL or use store: false",
        ));
    }
    if bytes > limit {
        return Err(ApiError::invalid(
            Some("input"),
            format!(
                "store: true cannot persist {bytes} bytes of inline media; \
                 the limit is {limit} bytes. Send an HTTPS URL, a file id, or use store: false"
            ),
        ));
    }
    Ok(())
}

fn validate_magic(mime: &str, data: &str) -> Result<(), ApiError> {
    let expected = mime.trim().to_ascii_lowercase();
    if expected.is_empty() || expected == "application/octet-stream" {
        return Ok(());
    }
    let prefix = decode_base64_prefix(data, 16);
    let Some(actual) = sniff(&prefix) else {
        return Ok(());
    };
    if mime_matches(&expected, actual) {
        return Ok(());
    }
    Err(ApiError::invalid(
        Some("input"),
        format!("declared media type {expected:?} does not match the payload ({actual})"),
    ))
}

fn mime_matches(expected: &str, actual: &str) -> bool {
    if expected == actual {
        return true;
    }
    matches!(
        (expected, actual),
        ("image/jpg", "image/jpeg") | ("application/x-pdf", "application/pdf")
    )
}

fn sniff(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"%PDF-") {
        return Some("application/pdf");
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if data.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn media_type_from_filename(filename: &str) -> Option<&'static str> {
    let extension = filename.rsplit_once('.')?.1.to_ascii_lowercase();
    match extension.as_str() {
        "pdf" => Some("application/pdf"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn decode_base64_prefix(input: &str, max_bytes: usize) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(max_bytes.min(16));
    let mut buffer = 0u32;
    let mut bits = 0u8;

    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            break;
        }
        let Some(value) = base64_value(byte) else {
            break;
        };
        buffer = (buffer << 6) | u32::from(value);
        bits = bits.saturating_add(6);
        if bits >= 8 {
            bits -= 8;
            decoded.push((buffer >> bits) as u8);
            if decoded.len() >= max_bytes {
                break;
            }
        }
    }

    decoded
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

fn base64_decoded_len(input: &str) -> usize {
    let mut symbols = 0usize;
    let mut padding = 0usize;
    for byte in input.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        if byte == b'=' {
            padding = padding.saturating_add(1);
            continue;
        }
        symbols = symbols.saturating_add(1);
    }
    let bytes = symbols.saturating_mul(3) / 4;
    bytes.saturating_sub(padding.min(2))
}

fn validate_public_host(rest: &str) -> Result<(), ApiError> {
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();
    let host = if let Some(stripped) = authority.strip_prefix('[') {
        stripped.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    if host.is_empty() {
        return Err(ApiError::invalid(Some("input"), "a media URL has no host"));
    }

    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".localhost") || lower.ends_with(".local") {
        return Err(private_host());
    }
    if let Ok(ip) = host.parse::<IpAddr>()
        && is_non_public(ip)
    {
        return Err(private_host());
    }
    Ok(())
}

fn private_host() -> ApiError {
    ApiError::invalid(
        Some("input"),
        "media URLs may not point at localhost or a private network address",
    )
}

fn is_non_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip.is_unspecified()
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        }
        IpAddr::V6(ip) => {
            if let Some(mapped) = ip.to_ipv4_mapped() {
                return is_non_public(IpAddr::V4(mapped));
            }
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use respondi_ir::{Message, Role};

    fn limits() -> MediaLimits {
        MediaLimits {
            max_parts: 4,
            store_max_inline_bytes: 64,
        }
    }

    fn with_part(part: Part) -> Vec<Item> {
        vec![Item::Message(Message {
            role: Role::User,
            parts: vec![part],
            phase: None,
        })]
    }

    fn image(url: &str) -> Vec<Item> {
        with_part(Part::Image {
            url: url.to_owned(),
            detail: None,
        })
    }

    #[test]
    fn accepts_https_and_provider_urls() {
        for url in [
            "https://example.test/a.png",
            "http://example.test/a.png",
            "gs://bucket/a.png",
        ] {
            validate(&image(url), limits(), false).expect(url);
        }
    }

    #[test]
    fn rejects_local_and_private_urls() {
        for url in [
            "http://localhost/a.png",
            "http://127.0.0.1/a.png",
            "http://10.0.0.1/a.png",
            "http://192.168.1.2/a.png",
            "http://[::1]/a.png",
            "http://[::ffff:127.0.0.1]/a.png",
            "file:///etc/passwd",
            "ftp://example.test/a.png",
        ] {
            let error = validate(&image(url), limits(), false).expect_err(url);
            assert_eq!(error.code(), "invalid_request");
        }
    }

    #[test]
    fn rejects_too_many_media_parts() {
        let items = with_part(Part::Image {
            url: "https://example.test/a.png".to_owned(),
            detail: None,
        });
        let error = validate(
            &items,
            MediaLimits {
                max_parts: 0,
                ..limits()
            },
            false,
        );
        assert!(error.is_ok(), "zero disables the media-count check");

        let too_many = vec![
            Part::Image {
                url: "https://example.test/a.png".to_owned(),
                detail: None,
            },
            Part::Image {
                url: "https://example.test/b.png".to_owned(),
                detail: None,
            },
        ];
        let items = vec![Item::Message(Message {
            role: Role::User,
            parts: too_many,
            phase: None,
        })];
        let error = validate(
            &items,
            MediaLimits {
                max_parts: 1,
                ..limits()
            },
            false,
        )
        .expect_err("media");
        assert_eq!(error.code(), "invalid_request");

        let many = (0..5)
            .map(|index| Part::Image {
                url: format!("https://example.test/{index}.png"),
                detail: None,
            })
            .collect::<Vec<_>>();
        let items = vec![Item::Message(Message {
            role: Role::User,
            parts: many,
            phase: None,
        })];
        assert!(validate(&items, limits(), false).is_err());
    }

    #[test]
    fn allows_large_inline_media_without_a_store() {
        let data = format!("data:image/png;base64,{}", "A".repeat(1_000));
        validate(&image(&data), limits(), false).expect("no store");
    }

    #[test]
    fn rejects_large_inline_media_when_storing() {
        let data = format!("data:image/png;base64,{}", "A".repeat(1_000));
        let error = validate(&image(&data), limits(), true).expect_err("store limit");
        assert_eq!(error.code(), "invalid_request");
    }

    #[test]
    fn allows_small_inline_media_when_storing() {
        let data = format!("data:image/png;base64,{}", "A".repeat(16));
        validate(&image(&data), limits(), true).expect("small");
    }

    #[test]
    fn rejects_a_mismatched_magic_type() {
        let png = "data:application/pdf;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let error = validate(&image(png), limits(), false).expect_err("mismatch");
        assert_eq!(error.code(), "invalid_request");
    }

    #[test]
    fn checks_a_file_extension_only_when_the_magic_is_known() {
        let pdf = "data:application/pdf;base64,JVBERi0xLjQK";
        let file = with_part(Part::File {
            filename: Some("a.pdf".to_owned()),
            file_data: Some(pdf.to_owned()),
            file_url: None,
        });
        validate(&file, limits(), false).expect("pdf");

        let mismatched = with_part(Part::File {
            filename: Some("a.pdf".to_owned()),
            file_data: Some(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="
                    .to_owned(),
            ),
            file_url: None,
        });
        assert!(validate(&mismatched, limits(), false).is_err());
    }
}
