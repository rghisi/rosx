use crate::u16_at;
use alloc::vec::Vec;

pub const HEADER_BYTES: usize = 20;
pub const MAX_SEGMENT_BYTES: usize = 1480;

const OPTION_END_OF_LIST: u8 = 0;
const OPTION_NO_OPERATION: u8 = 1;
const OPTION_MAX_SEGMENT_SIZE: u8 = 2;
const FLAG_MASK: u16 = 0x001F;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum TcpError {
    TooShort,
    BadOffset,
    BadChecksum,
    BadOption,
    Oversize,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Default)]
pub struct Flags(u16);

impl Flags {
    pub const EMPTY: Flags = Flags(0);
    pub const FIN: Flags = Flags(0x0001);
    pub const SYN: Flags = Flags(0x0002);
    pub const RST: Flags = Flags(0x0004);
    pub const PSH: Flags = Flags(0x0008);
    pub const ACK: Flags = Flags(0x0010);

    pub const fn contains(self, flag: Flags) -> bool {
        self.0 & flag.0 == flag.0
    }

    pub const fn bits(self) -> u16 {
        self.0 & FLAG_MASK
    }

    pub const fn from_bits(bits: u16) -> Flags {
        Flags(bits & FLAG_MASK)
    }
}

impl core::ops::BitOr for Flags {
    type Output = Flags;

    fn bitor(self, other: Flags) -> Flags {
        Flags(self.0 | other.0)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Segment<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub sequence: u32,
    pub acknowledgement: u32,
    pub flags: Flags,
    pub window: u16,
    pub mss: Option<u16>,
    pub payload: &'a [u8],
}

#[derive(Debug, Copy, Clone)]
pub struct SegmentSpec<'a> {
    pub source_port: u16,
    pub destination_port: u16,
    pub sequence: u32,
    pub acknowledgement: u32,
    pub flags: Flags,
    pub window: u16,
    pub mss: Option<u16>,
    pub payload: &'a [u8],
}

pub fn seq_lt(a: u32, b: u32) -> bool {
    let diff = b.wrapping_sub(a);
    diff != 0 && diff & 0x8000_0000 == 0
}

pub fn seq_le(a: u32, b: u32) -> bool {
    a == b || seq_lt(a, b)
}

pub fn seq_diff(a: u32, b: u32) -> u32 {
    b.wrapping_sub(a)
}

fn checksum(source: [u8; 4], destination: [u8; 4], bytes: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    sum += u16::from_be_bytes([source[0], source[1]]) as u32;
    sum += u16::from_be_bytes([source[2], source[3]]) as u32;
    sum += u16::from_be_bytes([destination[0], destination[1]]) as u32;
    sum += u16::from_be_bytes([destination[2], destination[3]]) as u32;
    sum += 0x0006;
    sum += bytes.len() as u32;
    for word in bytes.chunks_exact(2) {
        sum += u16::from_be_bytes([word[0], word[1]]) as u32;
    }
    if let [odd] = bytes.chunks_exact(2).remainder() {
        sum += (*odd as u32) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

pub fn decode(
    source: [u8; 4],
    destination: [u8; 4],
    bytes: &[u8],
) -> Result<Segment<'_>, TcpError> {
    if bytes.len() < HEADER_BYTES {
        return Err(TcpError::TooShort);
    }
    let offset_words = bytes[12] >> 4;
    if offset_words < 5 || offset_words > 15 {
        return Err(TcpError::BadOffset);
    }
    let header_len = offset_words as usize * 4;
    if header_len > bytes.len() {
        return Err(TcpError::TooShort);
    }
    if checksum(source, destination, bytes) != 0 {
        return Err(TcpError::BadChecksum);
    }
    let mut mss = None;
    let mut cursor = HEADER_BYTES;
    while cursor < header_len {
        match bytes[cursor] {
            OPTION_END_OF_LIST => break,
            OPTION_NO_OPERATION => cursor += 1,
            kind => {
                if cursor + 2 > header_len {
                    return Err(TcpError::BadOption);
                }
                let length = bytes[cursor + 1] as usize;
                if length < 2 || cursor + length > header_len {
                    return Err(TcpError::BadOption);
                }
                if kind == OPTION_MAX_SEGMENT_SIZE {
                    if length != 4 {
                        return Err(TcpError::BadOption);
                    }
                    mss = Some(u16_at(bytes, cursor + 2));
                }
                cursor += length;
            }
        }
    }
    Ok(Segment {
        source_port: u16_at(bytes, 0),
        destination_port: u16_at(bytes, 2),
        sequence: u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        acknowledgement: u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        flags: Flags::from_bits(u16_at(bytes, 12)),
        window: u16_at(bytes, 14),
        mss,
        payload: &bytes[header_len..],
    })
}

pub fn encode(
    source: [u8; 4],
    destination: [u8; 4],
    spec: &SegmentSpec<'_>,
    out: &mut Vec<u8>,
) -> Result<(), TcpError> {
    let carries_mss = spec.flags.contains(Flags::SYN) && spec.mss.is_some();
    let header_len = HEADER_BYTES + usize::from(carries_mss) * 4;
    if header_len + spec.payload.len() > MAX_SEGMENT_BYTES {
        return Err(TcpError::Oversize);
    }
    let start = out.len();
    out.resize(start + header_len + spec.payload.len(), 0);
    out[start..start + 2].copy_from_slice(&spec.source_port.to_be_bytes());
    out[start + 2..start + 4].copy_from_slice(&spec.destination_port.to_be_bytes());
    out[start + 4..start + 8].copy_from_slice(&spec.sequence.to_be_bytes());
    out[start + 8..start + 12].copy_from_slice(&spec.acknowledgement.to_be_bytes());
    out[start + 12] = ((header_len / 4) as u8) << 4;
    out[start + 13] = spec.flags.bits() as u8;
    out[start + 14..start + 16].copy_from_slice(&spec.window.to_be_bytes());
    if carries_mss {
        let mss = spec.mss.expect("the MSS option rides a SYN that carries one");
        out[start + 20] = OPTION_MAX_SEGMENT_SIZE;
        out[start + 21] = 4;
        out[start + 22..start + 24].copy_from_slice(&mss.to_be_bytes());
    }
    out[start + header_len..].copy_from_slice(spec.payload);
    let sum = checksum(source, destination, &out[start..]);
    out[start + 16..start + 18].copy_from_slice(&sum.to_be_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: [u8; 4] = [10, 0, 2, 15];
    const DST: [u8; 4] = [10, 0, 2, 2];

    fn syn_with_mss() -> Vec<u8> {
        let spec = SegmentSpec {
            source_port: 49152,
            destination_port: 80,
            sequence: 0xdead_beef,
            acknowledgement: 0,
            flags: Flags::SYN,
            window: 8192,
            mss: Some(1460),
            payload: &[],
        };
        let mut out = Vec::new();
        encode(SRC, DST, &spec, &mut out).expect("SYN encodes");
        out
    }

    fn reseal(bytes: &mut [u8]) {
        bytes[16..18].copy_from_slice(&[0, 0]);
        let sum = checksum(SRC, DST, bytes);
        bytes[16..18].copy_from_slice(&sum.to_be_bytes());
    }

    fn hand_built(options: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(&49152u16.to_be_bytes());
        bytes.extend_from_slice(&80u16.to_be_bytes());
        bytes.extend_from_slice(&0x0001_0000u32.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&[0x50, 0x10]);
        bytes.extend_from_slice(&8192u16.to_be_bytes());
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(options);
        bytes.extend_from_slice(payload);
        bytes[12] =
            ((((HEADER_BYTES + options.len()) + 3) / 4) as u8) << 4;
        bytes[16..18].copy_from_slice(&[0, 0]);
        let sum = checksum(SRC, DST, &bytes);
        bytes[16..18].copy_from_slice(&sum.to_be_bytes());
        bytes
    }

    #[test]
    fn a_syn_with_mss_round_trips() {
        let bytes = syn_with_mss();
        assert_eq!(bytes.len(), 24);
        let segment = decode(SRC, DST, &bytes).expect("SYN decodes");
        assert_eq!(segment.source_port, 49152);
        assert_eq!(segment.destination_port, 80);
        assert_eq!(segment.sequence, 0xdead_beef);
        assert_eq!(segment.acknowledgement, 0);
        assert!(segment.flags.contains(Flags::SYN));
        assert!(!segment.flags.contains(Flags::ACK));
        assert_eq!(segment.window, 8192);
        assert_eq!(segment.mss, Some(1460));
        assert!(segment.payload.is_empty());
    }

    #[test]
    fn a_data_segment_with_an_odd_payload_checksums_and_decodes() {
        let spec = SegmentSpec {
            source_port: 80,
            destination_port: 49152,
            sequence: 7,
            acknowledgement: 8,
            flags: Flags::ACK | Flags::PSH,
            window: 4096,
            mss: None,
            payload: &[1, 2, 3, 4, 5],
        };
        let mut out = Vec::new();
        encode(SRC, DST, &spec, &mut out).expect("data segment encodes");
        assert_eq!(out.len(), 25);
        let segment = decode(DST, SRC, &out).expect("data segment decodes");
        assert_eq!(segment.flags, Flags::ACK | Flags::PSH);
        assert_eq!(segment.sequence, 7);
        assert_eq!(segment.acknowledgement, 8);
        assert_eq!(segment.mss, None);
        assert_eq!(segment.payload, &[1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_flipped_payload_byte_fails_the_checksum() {
        let mut bytes = hand_built(&[], &[0xaa, 0xbb, 0xcc]);
        bytes[20] ^= 0x01;
        assert_eq!(
            decode(SRC, DST, &bytes).unwrap_err(),
            TcpError::BadChecksum
        );
    }

    #[test]
    fn a_flipped_pseudo_header_address_byte_fails_the_checksum() {
        let bytes = hand_built(&[], &[0xaa]);
        let wrong_source = [10, 0, 2, 99];
        assert_eq!(
            decode(wrong_source, DST, &bytes).unwrap_err(),
            TcpError::BadChecksum
        );
        let wrong_destination = [10, 0, 3, 2];
        assert_eq!(
            decode(SRC, wrong_destination, &bytes).unwrap_err(),
            TcpError::BadChecksum
        );
    }

    #[test]
    fn a_bad_data_offset_is_refused() {
        for offset_words in [0u8, 1, 4] {
            let mut bytes = syn_with_mss();
            bytes[12] = (offset_words << 4) | (bytes[12] & 0x0F);
            reseal(&mut bytes);
            assert_eq!(
                decode(SRC, DST, &bytes).unwrap_err(),
                TcpError::BadOffset,
                "offset {offset_words} accepted"
            );
        }
    }

    #[test]
    fn truncation_at_every_length_errors_and_never_panics() {
        let full = syn_with_mss();
        for length in 0..full.len() {
            let result = decode(SRC, DST, &full[..length]);
            assert!(result.is_err(), "length {length} decoded");
        }
        let with_payload = hand_built(&[], &[1, 2, 3, 4, 5, 6, 7]);
        for length in 0..with_payload.len() {
            let _ = decode(SRC, DST, &with_payload[..length]);
        }
    }

    #[test]
    fn unknown_options_are_skipped() {
        let bytes = hand_built(
            &[
                OPTION_NO_OPERATION,
                OPTION_MAX_SEGMENT_SIZE,
                4,
                0x05, 0xb4,
                8,
                4,
                1, 2,
                OPTION_NO_OPERATION,
                OPTION_NO_OPERATION,
                OPTION_END_OF_LIST,
            ],
            &[0xab],
        );
        let segment = decode(SRC, DST, &bytes).expect("options skipped");
        assert_eq!(segment.mss, Some(1460));
        assert_eq!(segment.payload, &[0xab]);
    }

    #[test]
    fn malformed_options_are_refused() {
        let missing_length = hand_built(&[OPTION_NO_OPERATION, 8, 0], &[1]);
        assert_eq!(
            decode(SRC, DST, &missing_length).unwrap_err(),
            TcpError::BadOption
        );
        let overrun = hand_built(&[8, 12, 1, 2, 3, 4, 5], &[1]);
        assert_eq!(decode(SRC, DST, &overrun).unwrap_err(), TcpError::BadOption);
        let bad_mss = hand_built(&[2, 6, 0, 0, 0, 0, 0, 0], &[1]);
        assert_eq!(decode(SRC, DST, &bad_mss).unwrap_err(), TcpError::BadOption);
    }

    #[test]
    fn sequence_arithmetic_agrees_across_the_wrap() {
        assert!(seq_lt(u32::MAX - 1, 1));
        assert!(!seq_lt(1, u32::MAX - 1));
        assert!(seq_lt(0, u32::MAX / 2));
        assert!(!seq_lt(u32::MAX / 2, 0));
        assert!(seq_le(5, 5));
        assert!(seq_le(u32::MAX, 0));
        assert!(!seq_le(0, u32::MAX));
        assert_eq!(seq_diff(u32::MAX - 1, 1), 3);
        assert_eq!(seq_diff(1, u32::MAX - 1), u32::MAX - 2);
        assert_eq!(seq_diff(7, 7), 0);
        for delta in 0..1000u32 {
            let a = u32::MAX - delta;
            let b = delta + 1;
            assert!(seq_lt(a, b));
            assert!(!seq_lt(b, a));
            assert_eq!(seq_diff(a, b), 2 * delta + 2);
        }
    }

    #[test]
    fn the_segment_ceiling_is_refused_at_one_byte_over() {
        let base = SegmentSpec {
            source_port: 1,
            destination_port: 2,
            sequence: 0,
            acknowledgement: 0,
            flags: Flags::ACK,
            window: 0,
            mss: None,
            payload: &[],
        };
        let fits = vec![0u8; MAX_SEGMENT_BYTES - HEADER_BYTES];
        let spec = SegmentSpec {
            payload: &fits,
            ..base
        };
        let mut out = Vec::new();
        encode(SRC, DST, &spec, &mut out).expect("1480-byte segment encodes");
        assert_eq!(out.len(), MAX_SEGMENT_BYTES);
        let oversized = vec![0u8; MAX_SEGMENT_BYTES - HEADER_BYTES + 1];
        let spec = SegmentSpec {
            payload: &oversized,
            ..base
        };
        assert_eq!(encode(SRC, DST, &spec, &mut out), Err(TcpError::Oversize));

        let syn_fits = vec![0u8; MAX_SEGMENT_BYTES - HEADER_BYTES - 4];
        let spec = SegmentSpec {
            flags: Flags::SYN,
            mss: Some(1460),
            payload: &syn_fits,
            ..base
        };
        out.clear();
        encode(SRC, DST, &spec, &mut out).expect("SYN with MSS at the ceiling encodes");
        assert_eq!(out.len(), MAX_SEGMENT_BYTES);
        let syn_over = vec![0u8; MAX_SEGMENT_BYTES - HEADER_BYTES - 3];
        let spec = SegmentSpec {
            payload: &syn_over,
            ..spec
        };
        assert_eq!(encode(SRC, DST, &spec, &mut out), Err(TcpError::Oversize));
    }

    #[test]
    fn the_wire_image_of_a_plain_ack_is_pinned() {
        let spec = SegmentSpec {
            source_port: 49152,
            destination_port: 80,
            sequence: 1,
            acknowledgement: 2,
            flags: Flags::ACK,
            window: 8192,
            mss: None,
            payload: &[],
        };
        let mut out = Vec::new();
        encode(SRC, DST, &spec, &mut out).expect("encodes");
        assert_eq!(out.len(), 20);
        assert_eq!(out[12], 0x50);
        assert_eq!(out[13], Flags::ACK.bits() as u8);
        let segment = decode(SRC, DST, &out).expect("decodes");
        assert_eq!(segment.flags.bits(), Flags::ACK.bits());
    }
}
