//! Pure validation policy for signed OTA HTTP asset responses.
//!
//! Kept independent of Nanofish and the ESP32 runtime so the exact production
//! acceptance rules can be exercised in host tests.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResponseValidationError {
    InvalidStatus { actual: u16 },
    ContentLengthCount { actual: usize },
    InvalidContentLength,
    ContentLengthMismatch { actual: u32, expected: u32 },
    ContentTypeCount { actual: usize },
    InvalidContentType,
    UnsupportedHeader,
}

pub fn validate_response<'a, I>(status_code: u16, headers: I, expected_length: u32)
    -> Result<(), ResponseValidationError>
where I: IntoIterator<Item = (&'a str, &'a str)>
{
    if status_code != 200 {
        return Err(ResponseValidationError::InvalidStatus { actual: status_code });
    }
    let mut content_length = None;
    let mut content_length_count = 0usize;
    let mut content_type = None;
    let mut content_type_count = 0usize;
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("content-length") {
            content_length_count += 1;
            content_length = Some(value);
        } else if name.eq_ignore_ascii_case("content-type") {
            content_type_count += 1;
            content_type = Some(value);
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            || name.eq_ignore_ascii_case("content-encoding")
            || name.eq_ignore_ascii_case("content-range")
            || name.eq_ignore_ascii_case("location")
            || name.eq_ignore_ascii_case("trailer")
        {
            return Err(ResponseValidationError::UnsupportedHeader);
        }
    }
    if content_length_count != 1 {
        return Err(ResponseValidationError::ContentLengthCount { actual: content_length_count });
    }
    let actual_length = content_length.and_then(|value| value.parse::<u32>().ok())
        .ok_or(ResponseValidationError::InvalidContentLength)?;
    if actual_length != expected_length {
        return Err(ResponseValidationError::ContentLengthMismatch { actual: actual_length, expected: expected_length });
    }
    // Content-Type is advisory metadata. GitHub's release-asset CDN may
    // omit it, so accept absence while rejecting duplicates and unexpected
    // values when the server does provide it. The signed manifest and image
    // digest, not this header, establish firmware authenticity.
    if content_type_count > 1 {
        return Err(ResponseValidationError::ContentTypeCount { actual: content_type_count });
    }
    if content_type_count == 1 && content_type != Some("application/octet-stream") {
        return Err(ResponseValidationError::InvalidContentType);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const VALID: [(&str, &str); 2] = [
        ("content-length", "216"),
        ("content-type", "application/octet-stream"),
    ];

    #[test]
    fn accepts_exact_signed_asset_response() {
        assert_eq!(validate_response(200, VALID, 216), Ok(()));
    }

    #[test]
    fn header_names_are_case_insensitive() {
        let headers = [("Content-Length", "216"), ("CONTENT-TYPE", "application/octet-stream")];
        assert_eq!(validate_response(200, headers, 216), Ok(()));
    }

    #[test]
    fn rejects_non_success_status() {
        assert_eq!(validate_response(206, VALID, 216), Err(ResponseValidationError::InvalidStatus { actual: 206 }));
    }

    #[test]
    fn requires_exactly_one_content_length() {
        assert_eq!(validate_response(200, [("content-type", "application/octet-stream")], 216),
            Err(ResponseValidationError::ContentLengthCount { actual: 0 }));
        let duplicate = [("content-length", "216"), ("Content-Length", "216"), ("content-type", "application/octet-stream")];
        assert_eq!(validate_response(200, duplicate, 216), Err(ResponseValidationError::ContentLengthCount { actual: 2 }));
    }

    #[test]
    fn rejects_malformed_or_mismatched_content_length() {
        let malformed = [("content-length", "216, 216"), ("content-type", "application/octet-stream")];
        assert_eq!(validate_response(200, malformed, 216), Err(ResponseValidationError::InvalidContentLength));
        assert_eq!(validate_response(200, VALID, 215), Err(ResponseValidationError::ContentLengthMismatch { actual: 216, expected: 215 }));
    }

    #[test]
    fn accepts_missing_content_type_but_validates_it_when_present() {
        assert_eq!(validate_response(200, [("content-length", "216")], 216), Ok(()));
        assert_eq!(validate_response(200, VALID, 216), Ok(()));
        let duplicate = [("content-length", "216"), ("content-type", "application/octet-stream"), ("Content-Type", "application/octet-stream")];
        assert_eq!(validate_response(200, duplicate, 216), Err(ResponseValidationError::ContentTypeCount { actual: 2 }));
        let unexpected = [("content-length", "216"), ("content-type", "text/html")];
        assert_eq!(validate_response(200, unexpected, 216), Err(ResponseValidationError::InvalidContentType));
    }

    #[test]
    fn rejects_transfer_encoding_content_encoding_ranges_redirects_and_trailers() {
        for name in ["transfer-encoding", "content-encoding", "content-range", "location", "trailer"] {
            let headers = [("content-length", "216"), ("content-type", "application/octet-stream"), (name, "chunked")];
            assert_eq!(validate_response(200, headers, 216), Err(ResponseValidationError::UnsupportedHeader), "must reject {name}");
        }
    }
}
