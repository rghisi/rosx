#![cfg_attr(not(test), no_std)]

extern crate alloc;

use alloc::vec::Vec;

pub const MAX_HEAD_BYTES: usize = 1024;

const GET: &[u8] = b"GET";
const HTTP_1: &[u8] = b"HTTP/1.";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Request<'a> {
    pub path: &'a [u8],
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Parse<'a> {
    Incomplete,
    Request(Request<'a>),
    BadRequest,
    MethodNotAllowed,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Status {
    Ok,
    BadRequest,
    NotFound,
    MethodNotAllowed,
}

impl Status {
    fn code(self) -> u16 {
        match self {
            Status::Ok => 200,
            Status::BadRequest => 400,
            Status::NotFound => 404,
            Status::MethodNotAllowed => 405,
        }
    }

    fn reason(self) -> &'static [u8] {
        match self {
            Status::Ok => b"OK",
            Status::BadRequest => b"Bad Request",
            Status::NotFound => b"Not Found",
            Status::MethodNotAllowed => b"Method Not Allowed",
        }
    }
}

pub fn parse_request_head(buf: &[u8]) -> Parse<'_> {
    let mut start = 0;
    let mut end = None;
    while let Some(offset) = buf[start..].iter().position(|byte| *byte == b'\n') {
        let newline = start + offset;
        let line = buf[start..newline]
            .strip_suffix(b"\r")
            .unwrap_or(&buf[start..newline]);
        if line.is_empty() {
            end = Some(newline + 1);
            break;
        }
        start = newline + 1;
    }
    let Some(end) = end else {
        return if buf.len() > MAX_HEAD_BYTES {
            Parse::BadRequest
        } else {
            Parse::Incomplete
        };
    };
    if end > MAX_HEAD_BYTES {
        return Parse::BadRequest;
    }
    let newline = buf[..end]
        .iter()
        .position(|byte| *byte == b'\n')
        .expect("a head ends with a blank line");
    let request_line = buf[..newline].strip_suffix(b"\r").unwrap_or(&buf[..newline]);
    let mut fields = request_line.split(|byte| *byte == b' ');
    let method = fields.next().unwrap_or(b"");
    let Some(path) = fields.next() else {
        return Parse::BadRequest;
    };
    let Some(version) = fields.next() else {
        return Parse::BadRequest;
    };
    if method.is_empty() || path.is_empty() || !version.starts_with(HTTP_1) || fields.next().is_some()
    {
        return Parse::BadRequest;
    }
    if method != GET {
        return Parse::MethodNotAllowed;
    }
    Parse::Request(Request { path })
}

pub fn encode_response_head(status: Status, content_length: u64, out: &mut Vec<u8>) {
    out.extend_from_slice(b"HTTP/1.0 ");
    write_decimal(out, u64::from(status.code()));
    out.push(b' ');
    out.extend_from_slice(status.reason());
    out.extend_from_slice(b"\r\nContent-Length: ");
    write_decimal(out, content_length);
    out.extend_from_slice(b"\r\nConnection: close\r\n\r\n");
}

fn write_decimal(out: &mut Vec<u8>, value: u64) {
    let mut digits = [0u8; 20];
    let mut position = digits.len();
    let mut value = value;
    loop {
        position -= 1;
        digits[position] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[position..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head_with_path_length(length: usize) -> Vec<u8> {
        let mut path = Vec::from(b"/");
        path.resize(length, b'x');
        let mut buf = Vec::from(b"GET ");
        buf.extend_from_slice(&path);
        buf.extend_from_slice(b" HTTP/1.0\r\n\r\n");
        buf
    }

    #[test]
    fn a_head_without_its_blank_line_is_incomplete() {
        assert_eq!(parse_request_head(b""), Parse::Incomplete);
        assert_eq!(parse_request_head(b"GET / HTT"), Parse::Incomplete);
        assert_eq!(parse_request_head(b"GET / HTTP/1.0\r\n"), Parse::Incomplete);
        assert_eq!(
            parse_request_head(b"GET / HTTP/1.0\r\nHost: example\r\n"),
            Parse::Incomplete
        );
    }

    #[test]
    fn a_complete_head_yields_its_path_and_ignores_the_headers() {
        assert_eq!(
            parse_request_head(b"GET /file HTTP/1.0\r\n\r\n"),
            Parse::Request(Request { path: b"/file" })
        );
        assert_eq!(
            parse_request_head(b"GET /x HTTP/1.1\r\nHost: example\r\nAccept: *\r\n\r\n"),
            Parse::Request(Request { path: b"/x" })
        );
    }

    #[test]
    fn a_head_over_one_kib_is_a_bad_request() {
        let mut buf = Vec::from(b"GET / HTTP/1.0\r\n");
        buf.extend_from_slice(&[b'x'; MAX_HEAD_BYTES]);
        assert_eq!(parse_request_head(&buf), Parse::BadRequest);
        let exact = head_with_path_length(MAX_HEAD_BYTES - 17);
        assert_eq!(exact.len(), MAX_HEAD_BYTES);
        match parse_request_head(&exact) {
            Parse::Request(request) => assert_eq!(request.path.len(), MAX_HEAD_BYTES - 17),
            other => panic!("{other:?}"),
        }
        let over = head_with_path_length(MAX_HEAD_BYTES - 16);
        assert_eq!(over.len(), MAX_HEAD_BYTES + 1);
        assert_eq!(parse_request_head(&over), Parse::BadRequest);
    }

    #[test]
    fn a_method_other_than_get_is_method_not_allowed() {
        assert_eq!(
            parse_request_head(b"POST / HTTP/1.0\r\n\r\n"),
            Parse::MethodNotAllowed
        );
        assert_eq!(
            parse_request_head(b"HEAD / HTTP/1.1\r\n\r\n"),
            Parse::MethodNotAllowed
        );
    }

    #[test]
    fn a_malformed_request_line_is_a_bad_request() {
        assert_eq!(parse_request_head(b"NOTAREQUEST\r\n\r\n"), Parse::BadRequest);
        assert_eq!(parse_request_head(b"\r\n\r\n"), Parse::BadRequest);
        assert_eq!(parse_request_head(b"GET /\r\n\r\n"), Parse::BadRequest);
        assert_eq!(parse_request_head(b"GET / FTP\r\n\r\n"), Parse::BadRequest);
        assert_eq!(parse_request_head(b"GET  HTTP/1.0\r\n\r\n"), Parse::BadRequest);
        assert_eq!(
            parse_request_head(b"GET / HTTP/1.0 extra\r\n\r\n"),
            Parse::BadRequest
        );
    }

    #[test]
    fn the_response_head_bytes_are_pinned() {
        let mut out = Vec::new();
        encode_response_head(Status::Ok, 5, &mut out);
        assert_eq!(
            out,
            b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\n"
        );
        out.clear();
        encode_response_head(Status::NotFound, 0, &mut out);
        assert_eq!(
            out,
            b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        out.clear();
        encode_response_head(Status::BadRequest, 1_844_674_407_370_955_161, &mut out);
        assert_eq!(
            out,
            b"HTTP/1.0 400 Bad Request\r\nContent-Length: 1844674407370955161\r\nConnection: close\r\n\r\n"
        );
        out.clear();
        encode_response_head(Status::MethodNotAllowed, u64::MAX, &mut out);
        assert_eq!(
            out,
            b"HTTP/1.0 405 Method Not Allowed\r\nContent-Length: 18446744073709551615\r\nConnection: close\r\n\r\n"
        );
    }
}
