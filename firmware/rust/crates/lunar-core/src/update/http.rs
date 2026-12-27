//! Strict HTTP/1.1 response framing for signed OTA objects.
//!
//! The transport is deliberately certificate-independent: OTA uses direct
//! HTTP and authenticates release bytes with the embedded Ed25519 key. This
//! parser accepts only bounded, unambiguous responses and never follows redirects.

pub const MAX_HEADER_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseError {
    Incomplete,
    HeaderTooLarge,
    InvalidStatusLine,
    InvalidHeader,
    DuplicateContentLength,
    InvalidContentLength,
    UnsupportedTransferEncoding,
    UnsupportedContentEncoding,
    RedirectNotAllowed,
    InvalidStatus,
    UnexpectedLength,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResponseHead {
    pub status: u16,
    pub content_length: Option<u32>,
}

fn parse_decimal(value: &[u8]) -> Result<u32, ParseError> {
    if value.is_empty() {
        return Err(ParseError::InvalidContentLength);
    }
    let mut result = 0u32;
    for byte in value {
        if !byte.is_ascii_digit() {
            return Err(ParseError::InvalidContentLength);
        }
        result = result
            .checked_mul(10)
            .and_then(|n| n.checked_add((byte - b'0') as u32))
            .ok_or(ParseError::InvalidContentLength)?;
    }
    Ok(result)
}

/// Parse one complete response head. Bytes after CRLF-CRLF are body bytes.
pub fn parse_response_head(input: &[u8]) -> Result<(ResponseHead, usize), ParseError> {
    let bounded_len = input.len().min(MAX_HEADER_BYTES);
    let terminator = input[..bounded_len]
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or(if input.len() >= MAX_HEADER_BYTES {
            ParseError::HeaderTooLarge
        } else {
            ParseError::Incomplete
        })?;
    let consumed = terminator + 4;
    let header = &input[..terminator + 2];

    let status_end = header
        .windows(2)
        .position(|window| window == b"\r\n")
        .ok_or(ParseError::InvalidStatusLine)?;
    let status_line = &header[..status_end];
    if !status_line.starts_with(b"HTTP/1.1 ")
        || status_line.len() < 12
        || !status_line[9..12].iter().all(u8::is_ascii_digit)
        || (status_line.len() > 12 && status_line[12] != b' ')
    {
        return Err(ParseError::InvalidStatusLine);
    }
    let status = ((status_line[9] - b'0') as u16) * 100
        + ((status_line[10] - b'0') as u16) * 10
        + (status_line[11] - b'0') as u16;

    let mut content_length = None;
    let mut cursor = status_end + 2;
    while cursor < header.len() {
        let end = header[cursor..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or(ParseError::InvalidHeader)?;
        let line = &header[cursor..cursor + end];
        cursor += end + 2;
        if line.is_empty() {
            break;
        }
        if line[0] == b' ' || line[0] == b'\t' {
            return Err(ParseError::InvalidHeader); // obsolete line folding
        }
        let colon = line.iter().position(|byte| *byte == b':')
            .ok_or(ParseError::InvalidHeader)?;
        let name = &line[..colon];
        if name.is_empty() || !name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'-') {
            return Err(ParseError::InvalidHeader);
        }
        let mut value = &line[colon + 1..];
        while value.first().is_some_and(|b| *b == b' ' || *b == b'\t') {
            value = &value[1..];
        }
        while value.last().is_some_and(|b| *b == b' ' || *b == b'\t') {
            value = &value[..value.len() - 1];
        }
        if value.iter().any(|b| (*b < 0x20 && *b != b'\t') || *b == 0x7f) {
            return Err(ParseError::InvalidHeader);
        }

        if name.eq_ignore_ascii_case(b"content-length") {
            if content_length.is_some() {
                return Err(ParseError::DuplicateContentLength);
            }
            content_length = Some(parse_decimal(value)?);
        } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
            return Err(ParseError::UnsupportedTransferEncoding);
        } else if name.eq_ignore_ascii_case(b"content-encoding") {
            if !value.eq_ignore_ascii_case(b"identity") {
                return Err(ParseError::UnsupportedContentEncoding);
            }
        } else if name.eq_ignore_ascii_case(b"location") {
            return Err(ParseError::RedirectNotAllowed);
        }
    }

    Ok((ResponseHead { status, content_length }, consumed))
}

/// Require an exact, unredirected 200 response of the signed object length.
pub fn validate_object_response(
    head: &ResponseHead,
    expected_length: u32,
) -> Result<(), ParseError> {
    if head.status != 200 {
        return Err(if (300..400).contains(&head.status) {
            ParseError::RedirectNotAllowed
        } else {
            ParseError::InvalidStatus
        });
    }
    match head.content_length {
        Some(length) if length == expected_length => Ok(()),
        _ => Err(ParseError::UnexpectedLength),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bounded_response_and_preserves_body_boundary() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 268\r\nCache-Control: no-store\r\n\r\nBODY";
        let (head, consumed) = parse_response_head(raw).unwrap();
        assert_eq!(head, ResponseHead { status: 200, content_length: Some(268) });
        assert_eq!(&raw[consumed..], b"BODY");
        assert_eq!(validate_object_response(&head, 268), Ok(()));
    }

    #[test]
    fn header_names_are_case_insensitive_and_whitespace_is_trimmed() {
        let (head, _) = parse_response_head(
            b"HTTP/1.1 200 OK\r\ncontent-length:\t268 \r\n\r\n"
        ).unwrap();
        assert_eq!(head.content_length, Some(268));
    }

    #[test]
    fn rejects_duplicate_content_lengths_even_when_equal() {
        assert_eq!(
            parse_response_head(
                b"HTTP/1.1 200 OK\r\nContent-Length: 268\r\nContent-Length: 268\r\n\r\n"
            ),
            Err(ParseError::DuplicateContentLength)
        );
    }

    #[test]
    fn rejects_conflicting_lengths_and_numeric_overflow() {
        for raw in [
            &b"HTTP/1.1 200 OK\r\nContent-Length: 268\r\nContent-Length: 269\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 4294967296\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 26x\r\n\r\n"[..],
        ] {
            assert!(parse_response_head(raw).is_err());
        }
    }

    #[test]
    fn rejects_chunked_compressed_and_redirected_responses() {
        for raw in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 1\r\n\r\n"[..],
            &b"HTTP/1.1 302 Found\r\nLocation: https://attacker.invalid/\r\nContent-Length: 0\r\n\r\n"[..],
        ] {
            assert!(parse_response_head(raw).is_err());
        }
    }

    #[test]
    fn rejects_malformed_status_headers_and_obs_fold() {
        for raw in [
            &b"HTTP/1.0 200 OK\r\nContent-Length: 1\r\n\r\n"[..],
            &b"HTTP/1.1 20 OK\r\nContent-Length: 1\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\n folded: value\r\nContent-Length: 1\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nBad Header: value\r\nContent-Length: 1\r\n\r\n"[..],
            &b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nX: a\x01b\r\n\r\n"[..],
        ] {
            assert!(parse_response_head(raw).is_err());
        }
    }

    #[test]
    fn incomplete_and_oversized_headers_are_distinct() {
        assert_eq!(
            parse_response_head(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n"),
            Err(ParseError::Incomplete)
        );
        let too_large = [b'A'; MAX_HEADER_BYTES];
        assert_eq!(parse_response_head(&too_large), Err(ParseError::HeaderTooLarge));
    }

    #[test]
    fn exact_status_and_signed_length_are_mandatory() {
        let (redirect, _) = parse_response_head(
            b"HTTP/1.1 301 Moved\r\nContent-Length: 268\r\n\r\n"
        ).unwrap();
        assert_eq!(
            validate_object_response(&redirect, 268),
            Err(ParseError::RedirectNotAllowed)
        );
        let (wrong, _) = parse_response_head(
            b"HTTP/1.1 200 OK\r\nContent-Length: 267\r\n\r\n"
        ).unwrap();
        assert_eq!(
            validate_object_response(&wrong, 268),
            Err(ParseError::UnexpectedLength)
        );
    }
}
