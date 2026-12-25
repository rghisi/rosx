use crate::ipc::MESSAGE_PAYLOAD_BYTES;

pub const KPIPED_SERVICE_NAME: &str = "kpiped/kpiped0";
pub const MAX_PIPES: usize = 16;
pub const RING_BYTES: usize = 1024;
pub const STDIO_MARKER_BYTE: u8 = 0x01;

pub const OP_CREATE: u8 = 1;
pub const OP_WRITE: u8 = 2;
pub const OP_WRITE_BULK: u8 = 3;
pub const OP_READ: u8 = 4;
pub const OP_CLOSE: u8 = 5;

pub const REPLY_CREATED: u8 = 16;
pub const REPLY_WROTE: u8 = 17;
pub const REPLY_DATA: u8 = 18;
pub const REPLY_DATA_BULK: u8 = 19;
pub const REPLY_EOF: u8 = 20;
pub const REPLY_ERROR: u8 = 22;

pub const ERROR_NO_SUCH_PIPE: u8 = 1;
pub const ERROR_BUSY: u8 = 2;
pub const ERROR_BROKEN_PIPE: u8 = 3;
pub const ERROR_TABLE_FULL: u8 = 4;
pub const ERROR_MALFORMED: u8 = 5;

pub const END_READER: u8 = 0;
pub const END_WRITER: u8 = 1;

const ID_OFFSET: usize = 1;
const WRITE_LEN_OFFSET: usize = 5;
const WRITE_BYTES_OFFSET: usize = 6;
const WRITE_BULK_TOKEN_OFFSET: usize = 5;
const READ_MAX_OFFSET: usize = 5;
const CLOSE_END_OFFSET: usize = 5;

pub const MAX_WRITE_INLINE: usize = MESSAGE_PAYLOAD_BYTES - WRITE_BYTES_OFFSET;
pub const MAX_DATA_INLINE: usize = MESSAGE_PAYLOAD_BYTES - 2;

const REPLY_COUNT_OFFSET: usize = 1;
const REPLY_LEN_OFFSET: usize = 1;
const REPLY_BYTES_OFFSET: usize = 2;
const REPLY_TOKEN_OFFSET: usize = 1;
const REPLY_CODE_OFFSET: usize = 1;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct PipeId(u32);

impl PipeId {
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u32 {
        self.0
    }

    pub const fn slot(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    pub const fn generation(self) -> u16 {
        ((self.0 >> 8) & 0xFFFF) as u16
    }

    pub const fn is_valid(self) -> bool {
        self.0 >> 24 == 0
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PipeRequest<'a> {
    Create,
    Write {
        id: PipeId,
        bytes: &'a [u8],
    },
    WriteBulk {
        id: PipeId,
        token: u32,
    },
    Read {
        id: PipeId,
        max: u16,
    },
    Close {
        id: PipeId,
        end: u8,
    },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PipeReply<'a> {
    Created {
        id: PipeId,
    },
    Wrote {
        count: u16,
    },
    Data {
        bytes: &'a [u8],
    },
    DataBulk {
        token: u32,
    },
    Eof,
    Error {
        code: u8,
    },
}

pub fn decode_request(data: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<PipeRequest<'_>> {
    match data[0] {
        OP_CREATE => Some(PipeRequest::Create),
        OP_WRITE => {
            let id = read_id(data)?;
            let len = data[WRITE_LEN_OFFSET] as usize;
            if len > MAX_WRITE_INLINE {
                return None;
            }
            Some(PipeRequest::Write {
                id,
                bytes: &data[WRITE_BYTES_OFFSET..WRITE_BYTES_OFFSET + len],
            })
        }
        OP_WRITE_BULK => {
            let id = read_id(data)?;
            Some(PipeRequest::WriteBulk {
                id,
                token: read_u32(data, WRITE_BULK_TOKEN_OFFSET),
            })
        }
        OP_READ => {
            let id = read_id(data)?;
            Some(PipeRequest::Read {
                id,
                max: u16::from_le_bytes(data[READ_MAX_OFFSET..READ_MAX_OFFSET + 2].try_into().unwrap()),
            })
        }
        OP_CLOSE => {
            let id = read_id(data)?;
            Some(PipeRequest::Close {
                id,
                end: data[CLOSE_END_OFFSET],
            })
        }
        _ => None,
    }
}

pub fn encode_create_request() -> [u8; MESSAGE_PAYLOAD_BYTES] {
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = OP_CREATE;
    data
}

pub fn encode_write_request(id: PipeId, bytes: &[u8]) -> Option<[u8; MESSAGE_PAYLOAD_BYTES]> {
    if bytes.len() > MAX_WRITE_INLINE {
        return None;
    }
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = OP_WRITE;
    write_id(&mut data, id);
    data[WRITE_LEN_OFFSET] = bytes.len() as u8;
    data[WRITE_BYTES_OFFSET..WRITE_BYTES_OFFSET + bytes.len()].copy_from_slice(bytes);
    Some(data)
}

pub fn encode_write_bulk_request(id: PipeId, token: u32) -> [u8; MESSAGE_PAYLOAD_BYTES] {
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = OP_WRITE_BULK;
    write_id(&mut data, id);
    data[WRITE_BULK_TOKEN_OFFSET..WRITE_BULK_TOKEN_OFFSET + 4].copy_from_slice(&token.to_le_bytes());
    data
}

pub fn encode_read_request(id: PipeId, max: u16) -> [u8; MESSAGE_PAYLOAD_BYTES] {
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = OP_READ;
    write_id(&mut data, id);
    data[READ_MAX_OFFSET..READ_MAX_OFFSET + 2].copy_from_slice(&max.to_le_bytes());
    data
}

pub fn encode_close_request(id: PipeId, end: u8) -> [u8; MESSAGE_PAYLOAD_BYTES] {
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    data[0] = OP_CLOSE;
    write_id(&mut data, id);
    data[CLOSE_END_OFFSET] = end;
    data
}

pub fn encode_reply(reply: &PipeReply<'_>) -> Option<[u8; MESSAGE_PAYLOAD_BYTES]> {
    let mut data = [0u8; MESSAGE_PAYLOAD_BYTES];
    match reply {
        PipeReply::Created { id } => {
            data[0] = REPLY_CREATED;
            write_id(&mut data, *id);
        }
        PipeReply::Wrote { count } => {
            data[0] = REPLY_WROTE;
            data[REPLY_COUNT_OFFSET..REPLY_COUNT_OFFSET + 2].copy_from_slice(&count.to_le_bytes());
        }
        PipeReply::Data { bytes } => {
            if bytes.len() > MAX_DATA_INLINE {
                return None;
            }
            data[0] = REPLY_DATA;
            data[REPLY_LEN_OFFSET] = bytes.len() as u8;
            data[REPLY_BYTES_OFFSET..REPLY_BYTES_OFFSET + bytes.len()].copy_from_slice(bytes);
        }
        PipeReply::DataBulk { token } => {
            data[0] = REPLY_DATA_BULK;
            data[REPLY_TOKEN_OFFSET..REPLY_TOKEN_OFFSET + 4].copy_from_slice(&token.to_le_bytes());
        }
        PipeReply::Eof => {
            data[0] = REPLY_EOF;
        }
        PipeReply::Error { code } => {
            data[0] = REPLY_ERROR;
            data[REPLY_CODE_OFFSET] = *code;
        }
    }
    Some(data)
}

pub fn decode_reply(data: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<PipeReply<'_>> {
    match data[0] {
        REPLY_CREATED => Some(PipeReply::Created {
            id: read_id(data)?,
        }),
        REPLY_WROTE => Some(PipeReply::Wrote {
            count: u16::from_le_bytes(data[REPLY_COUNT_OFFSET..REPLY_COUNT_OFFSET + 2].try_into().unwrap()),
        }),
        REPLY_DATA => {
            let len = data[REPLY_LEN_OFFSET] as usize;
            if len > MAX_DATA_INLINE {
                return None;
            }
            Some(PipeReply::Data {
                bytes: &data[REPLY_BYTES_OFFSET..REPLY_BYTES_OFFSET + len],
            })
        }
        REPLY_DATA_BULK => Some(PipeReply::DataBulk {
            token: read_u32(data, REPLY_TOKEN_OFFSET),
        }),
        REPLY_EOF => Some(PipeReply::Eof),
        REPLY_ERROR => Some(PipeReply::Error {
            code: data[REPLY_CODE_OFFSET],
        }),
        _ => None,
    }
}

fn write_id(data: &mut [u8; MESSAGE_PAYLOAD_BYTES], id: PipeId) {
    data[ID_OFFSET..ID_OFFSET + 4].copy_from_slice(&id.raw().to_le_bytes());
}

fn read_id(data: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<PipeId> {
    Some(PipeId::from_raw(read_u32(data, ID_OFFSET)))
}

fn read_u32(data: &[u8; MESSAGE_PAYLOAD_BYTES], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

#[cfg(feature = "alloc")]
mod marker {
    use super::{PipeId, STDIO_MARKER_BYTE};
    use alloc::string::String;

    pub const HEX_ID_DIGITS: usize = 8;
    const MARKER_HEAD: &str = "stdio=";
    const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

    #[derive(Debug, Copy, Clone, PartialEq, Eq)]
    pub struct Marker {
        pub stdin: Option<PipeId>,
        pub stdout: Option<PipeId>,
    }

    pub fn encode_marker(stdin: Option<PipeId>, stdout: Option<PipeId>) -> String {
        let mut out = String::from('\u{1}');
        out.push_str(MARKER_HEAD);
        let mut fields = 0;
        if let Some(id) = stdin {
            out.push_str("in:");
            write_hex(&mut out, id.raw());
            fields += 1;
        }
        if let Some(id) = stdout {
            if fields > 0 {
                out.push(',');
            }
            out.push_str("out:");
            write_hex(&mut out, id.raw());
        }
        out
    }

    pub fn parse_marker(marker: &str) -> Option<Marker> {
        let bytes = marker.as_bytes();
        if bytes.first()? != &STDIO_MARKER_BYTE {
            return None;
        }
        let body = marker[1..].strip_prefix(MARKER_HEAD)?;
        if body.is_empty() {
            return None;
        }
        let mut stdin = None;
        let mut stdout = None;
        for field in body.split(',') {
            let (key, value) = field.split_once(':')?;
            if value.len() != HEX_ID_DIGITS {
                return None;
            }
            if !value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
            {
                return None;
            }
            let raw = u32::from_str_radix(value, 16).ok()?;
            let slot = match key {
                "in" => &mut stdin,
                "out" => &mut stdout,
                _ => return None,
            };
            if slot.is_some() {
                return None;
            }
            *slot = Some(PipeId::from_raw(raw));
        }
        Some(Marker { stdin, stdout })
    }

    fn write_hex(out: &mut String, raw: u32) {
        for shift in (0..32).step_by(4).rev() {
            let digit = HEX_DIGITS[((raw >> shift) & 0xF) as usize];
            out.push(digit as char);
        }
    }
}

#[cfg(feature = "alloc")]
pub use marker::{Marker, encode_marker, parse_marker};

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_ID: PipeId = PipeId::from_raw(0x0001_0203);

    #[test]
    fn pipe_id_layout_pins_slot_generation_and_validity() {
        let id = PipeId::from_raw(0x0002_0105);
        assert_eq!(id.slot(), 5);
        assert_eq!(id.generation(), 0x0201);
        assert!(id.is_valid());
        assert!(!PipeId::from_raw(0x0100_0000).is_valid());
        assert!(PipeId::from_raw(0x00FF_FFFF).is_valid());
    }

    #[test]
    fn op_and_reply_tags_are_disjoint_and_pinned() {
        let ops = [OP_CREATE, OP_WRITE, OP_WRITE_BULK, OP_READ, OP_CLOSE];
        let replies = [
            REPLY_CREATED,
            REPLY_WROTE,
            REPLY_DATA,
            REPLY_DATA_BULK,
            REPLY_EOF,
            REPLY_ERROR,
        ];
        for op in ops {
            for reply in replies {
                assert_ne!(op, reply);
            }
        }
        assert_eq!(
            (OP_CREATE, OP_WRITE, OP_WRITE_BULK, OP_READ, OP_CLOSE),
            (1, 2, 3, 4, 5)
        );
        assert_eq!(
            (REPLY_CREATED, REPLY_WROTE, REPLY_DATA, REPLY_DATA_BULK, REPLY_EOF, REPLY_ERROR),
            (16, 17, 18, 19, 20, 22)
        );
        assert_eq!(
            (
                ERROR_NO_SUCH_PIPE,
                ERROR_BUSY,
                ERROR_BROKEN_PIPE,
                ERROR_TABLE_FULL,
                ERROR_MALFORMED
            ),
            (1, 2, 3, 4, 5)
        );
    }

    #[test]
    fn inline_write_fits_the_payload_budget() {
        assert_eq!(MAX_WRITE_INLINE, 54);
        assert_eq!(MAX_DATA_INLINE, 58);
        assert_eq!(MAX_WRITE_INLINE, MESSAGE_PAYLOAD_BYTES - 6);
        assert_eq!(MAX_DATA_INLINE, MESSAGE_PAYLOAD_BYTES - 2);
    }

    #[test]
    fn create_request_roundtrips() {
        let request = encode_create_request();
        assert_eq!(decode_request(&request), Some(PipeRequest::Create));
    }

    #[test]
    fn write_request_roundtrips() {
        let request = encode_write_request(SAMPLE_ID, b"hello").unwrap();
        assert_eq!(
            decode_request(&request),
            Some(PipeRequest::Write {
                id: SAMPLE_ID,
                bytes: b"hello"
            })
        );
    }

    #[test]
    fn write_request_at_the_inline_limit_roundtrips() {
        let bytes = [b'x'; MAX_WRITE_INLINE];
        let request = encode_write_request(SAMPLE_ID, &bytes).unwrap();
        assert_eq!(
            decode_request(&request),
            Some(PipeRequest::Write {
                id: SAMPLE_ID,
                bytes: &bytes
            })
        );
    }

    #[test]
    fn write_request_over_the_inline_limit_is_refused_at_encode() {
        let bytes = [b'x'; MAX_WRITE_INLINE + 1];
        assert_eq!(encode_write_request(SAMPLE_ID, &bytes), None);
    }

    #[test]
    fn write_request_with_an_overlong_len_byte_is_refused_at_decode() {
        let mut request = encode_write_request(SAMPLE_ID, b"hi").unwrap();
        request[WRITE_LEN_OFFSET] = (MAX_WRITE_INLINE + 1) as u8;
        assert_eq!(decode_request(&request), None);
    }

    #[test]
    fn write_bulk_request_roundtrips() {
        let request = encode_write_bulk_request(SAMPLE_ID, 0xABCD_1234);
        assert_eq!(
            decode_request(&request),
            Some(PipeRequest::WriteBulk {
                id: SAMPLE_ID,
                token: 0xABCD_1234
            })
        );
    }

    #[test]
    fn read_request_roundtrips() {
        let request = encode_read_request(SAMPLE_ID, 4096);
        assert_eq!(
            decode_request(&request),
            Some(PipeRequest::Read {
                id: SAMPLE_ID,
                max: 4096
            })
        );
    }

    #[test]
    fn close_request_roundtrips_both_ends() {
        for end in [END_READER, END_WRITER] {
            let request = encode_close_request(SAMPLE_ID, end);
            assert_eq!(
                decode_request(&request),
                Some(PipeRequest::Close { id: SAMPLE_ID, end })
            );
        }
    }

    #[test]
    fn unknown_op_is_rejected_at_decode() {
        let mut request = encode_create_request();
        request[0] = 99;
        assert_eq!(decode_request(&request), None);
    }

    #[test]
    fn created_reply_roundtrips() {
        let reply = PipeReply::Created { id: SAMPLE_ID };
        let data = encode_reply(&reply).unwrap();
        assert_eq!(decode_reply(&data), Some(reply));
    }

    #[test]
    fn wrote_reply_roundtrips() {
        let reply = PipeReply::Wrote { count: 4096 };
        let data = encode_reply(&reply).unwrap();
        assert_eq!(decode_reply(&data), Some(reply));
    }

    #[test]
    fn data_reply_roundtrips_up_to_the_inline_limit() {
        let bytes = [b'y'; MAX_DATA_INLINE];
        let reply = PipeReply::Data { bytes: &bytes };
        let data = encode_reply(&reply).unwrap();
        assert_eq!(decode_reply(&data), Some(reply));
        assert_eq!(
            encode_reply(&PipeReply::Data {
                bytes: &[b'y'; MAX_DATA_INLINE + 1]
            }),
            None
        );
    }

    #[test]
    fn data_bulk_reply_roundtrips() {
        let reply = PipeReply::DataBulk { token: 0x1234_5678 };
        let data = encode_reply(&reply).unwrap();
        assert_eq!(decode_reply(&data), Some(reply));
    }

    #[test]
    fn eof_and_error_replies_roundtrip() {
        let eof = encode_reply(&PipeReply::Eof).unwrap();
        assert_eq!(decode_reply(&eof), Some(PipeReply::Eof));
        let error = encode_reply(&PipeReply::Error {
            code: ERROR_BROKEN_PIPE,
        })
        .unwrap();
        assert_eq!(
            decode_reply(&error),
            Some(PipeReply::Error {
                code: ERROR_BROKEN_PIPE
            })
        );
    }

    #[test]
    fn unknown_reply_tag_is_rejected_at_decode() {
        let mut data = encode_reply(&PipeReply::Eof).unwrap();
        data[0] = 99;
        assert_eq!(decode_reply(&data), None);
    }

    #[test]
    fn reply_fields_are_little_endian_at_their_offsets() {
        let created = encode_reply(&PipeReply::Created { id: SAMPLE_ID }).unwrap();
        assert_eq!(created[0], REPLY_CREATED);
        assert_eq!(&created[ID_OFFSET..ID_OFFSET + 4], &SAMPLE_ID.raw().to_le_bytes());

        let wrote = encode_reply(&PipeReply::Wrote { count: 300 }).unwrap();
        assert_eq!(wrote[0], REPLY_WROTE);
        assert_eq!(&wrote[REPLY_COUNT_OFFSET..REPLY_COUNT_OFFSET + 2], &300u16.to_le_bytes());

        let bulk = encode_reply(&PipeReply::DataBulk { token: 0xDEAD_BEEF }).unwrap();
        assert_eq!(bulk[0], REPLY_DATA_BULK);
        assert_eq!(&bulk[REPLY_TOKEN_OFFSET..REPLY_TOKEN_OFFSET + 4], &0xDEAD_BEEFu32.to_le_bytes());
    }

    #[test]
    fn trailing_bytes_of_every_reply_stay_zero() {
        let replies = [
            encode_reply(&PipeReply::Created { id: SAMPLE_ID }).unwrap(),
            encode_reply(&PipeReply::Wrote { count: 7 }).unwrap(),
            encode_reply(&PipeReply::Data { bytes: b"tail" }).unwrap(),
            encode_reply(&PipeReply::DataBulk { token: 9 }).unwrap(),
            encode_reply(&PipeReply::Eof).unwrap(),
            encode_reply(&PipeReply::Error {
                code: ERROR_BUSY,
            })
            .unwrap(),
        ];
        for data in replies {
            let used = match data[0] {
                REPLY_CREATED | REPLY_DATA_BULK => 5,
                REPLY_WROTE => 3,
                REPLY_DATA => 2 + data[REPLY_LEN_OFFSET] as usize,
                REPLY_EOF => 1,
                _ => 2,
            };
            assert!(data[used..].iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn marker_roundtrips_both_ends() {
        let stdin = PipeId::from_raw(0x0000_0101);
        let stdout = PipeId::from_raw(0x0000_0202);
        let marker = encode_marker(Some(stdin), Some(stdout));
        assert_eq!(
            parse_marker(&marker),
            Some(Marker {
                stdin: Some(stdin),
                stdout: Some(stdout)
            })
        );
    }

    #[test]
    fn marker_roundtrips_one_sided_ends() {
        let stdin = PipeId::from_raw(0x0000_0101);
        let only_in = encode_marker(Some(stdin), None);
        assert_eq!(
            parse_marker(&only_in),
            Some(Marker {
                stdin: Some(stdin),
                stdout: None
            })
        );
        let only_out = encode_marker(None, Some(stdin));
        assert_eq!(
            parse_marker(&only_out),
            Some(Marker {
                stdin: None,
                stdout: Some(stdin)
            })
        );
    }

    #[test]
    fn marker_layout_pins_the_byte_prefix_head_and_hex() {
        let id = PipeId::from_raw(0x0000_01AB);
        let marker = encode_marker(None, Some(id));
        assert_eq!(marker.as_bytes()[0], STDIO_MARKER_BYTE);
        assert_eq!(marker, "\u{1}stdio=out:000001ab");
    }

    #[test]
    fn marker_rejects_malformed_forms() {
        let good = encode_marker(Some(PipeId::from_raw(0x0000_0101)), None);
        assert!(parse_marker(&good).is_some());
        let bad = [
            "",
            "stdio=in:00000101",
            "\u{1}stdio=",
            "\u{1}stdio=in:",
            "\u{1}stdio=in:0000101",
            "\u{1}stdio=in:000001011",
            "\u{1}stdio=in:0000010g",
            "\u{1}stdio=in:00000101,in:",
            "\u{1}stdio=in:00000101,in:00000202",
            "\u{1}stdio=out:00000101,out:00000202",
            "\u{1}stdio=foo:00000101",
            "\u{1}stdio=in00000101",
            "\u{1}stdio=in:00000101,",
            "\u{1}stdio=,in:00000101",
            "\u{1}stdin=in:00000101",
        ];
        for marker in bad {
            assert_eq!(parse_marker(marker), None, "must reject {marker:?}");
        }
    }

    #[test]
    fn marker_rejects_an_empty_field_set() {
        assert_eq!(parse_marker(&encode_marker(None, None)), None);
    }

    #[test]
    fn marker_hex_is_lowercase_and_full_width() {
        let id = PipeId::from_raw(0x00FF_00FF);
        let marker = encode_marker(Some(id), None);
        assert_eq!(marker, "\u{1}stdio=in:00ff00ff");
        assert_eq!(
            parse_marker("\u{1}stdio=in:00FF00FF"),
            None,
            "uppercase hex is not the wire form"
        );
    }
}
