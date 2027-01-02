use alloc::vec::Vec;

pub const SERVICE_NAME: &str = "tcp";
pub const FRAME_BYTES: usize = 60;
pub const IPV4_BYTES: usize = 4;
pub const MAX_PAYLOAD_BYTES: usize = 4096;

pub const CONNECT: u8 = 0x01;
pub const SEND: u8 = 0x02;
pub const RECV: u8 = 0x03;
pub const CLOSE: u8 = 0x04;
pub const ABORT: u8 = 0x05;
pub const LISTEN: u8 = 0x06;
pub const ACCEPT: u8 = 0x07;
pub const SHARE: u8 = 0x08;
pub const ADOPT: u8 = 0x09;

pub const REPLY_CONNECTED: u8 = 0x10;
pub const REPLY_SENT: u8 = 0x11;
pub const REPLY_DATA: u8 = 0x12;
pub const REPLY_CLOSED: u8 = 0x13;
pub const REPLY_ACK: u8 = 0x14;
pub const REPLY_ERR: u8 = 0x15;
pub const REPLY_LISTENING: u8 = 0x16;
pub const REPLY_ACCEPTED: u8 = 0x17;
pub const REPLY_SHARED: u8 = 0x18;

pub const LISTENER_BIT: u32 = 0x8000_0000;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Reason {
    Local,
    Reset,
    Timeout,
    Refused,
    Unreachable,
}

impl Reason {
    pub fn code(self) -> u8 {
        match self {
            Reason::Local => 0,
            Reason::Reset => 1,
            Reason::Timeout => 2,
            Reason::Refused => 3,
            Reason::Unreachable => 4,
        }
    }

    pub fn from_code(code: u8) -> Reason {
        match code {
            1 => Reason::Reset,
            2 => Reason::Timeout,
            3 => Reason::Refused,
            4 => Reason::Unreachable,
            _ => Reason::Local,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum ErrCode {
    NotConfigured,
    TooManyConnections,
    BadConnection,
    Busy,
    Oversize,
    Protocol,
    PortInUse,
}

impl ErrCode {
    pub fn code(self) -> u8 {
        match self {
            ErrCode::NotConfigured => 0,
            ErrCode::TooManyConnections => 1,
            ErrCode::BadConnection => 2,
            ErrCode::Busy => 3,
            ErrCode::Oversize => 4,
            ErrCode::Protocol => 5,
            ErrCode::PortInUse => 6,
        }
    }

    pub fn from_code(code: u8) -> ErrCode {
        match code {
            1 => ErrCode::TooManyConnections,
            2 => ErrCode::BadConnection,
            3 => ErrCode::Busy,
            4 => ErrCode::Oversize,
            5 => ErrCode::Protocol,
            6 => ErrCode::PortInUse,
            _ => ErrCode::NotConfigured,
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Request {
    Connect {
        address: [u8; IPV4_BYTES],
        port: u16,
    },
    Send {
        conn: u32,
        token: u32,
        length: u16,
    },
    Recv {
        conn: u32,
        max: u16,
    },
    Close {
        conn: u32,
    },
    Abort {
        conn: u32,
    },
    Listen {
        port: u16,
    },
    Accept {
        listener: u32,
    },
    Share {
        conn: u32,
    },
    Adopt {
        conn: u32,
        ticket: u32,
    },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Reply {
    Connected {
        conn: u32,
    },
    Sent {
        conn: u32,
        accepted: u16,
    },
    Data {
        conn: u32,
        token: u32,
        length: u16,
    },
    Closed {
        conn: u32,
        reason: Reason,
    },
    Ack {
        conn: u32,
    },
    Err {
        code: ErrCode,
        conn: u32,
    },
    Listening {
        listener: u32,
    },
    Accepted {
        conn: u32,
        address: [u8; IPV4_BYTES],
        port: u16,
    },
    Shared {
        conn: u32,
        ticket: u32,
    },
}

fn zero_tail(frame: &[u8; FRAME_BYTES], from: usize) -> Result<(), ErrCode> {
    if frame[from..].iter().any(|byte| *byte != 0) {
        Err(ErrCode::Protocol)
    } else {
        Ok(())
    }
}

fn read_u16(frame: &[u8; FRAME_BYTES], at: usize) -> u16 {
    u16::from_le_bytes(frame[at..at + 2].try_into().unwrap())
}

fn read_u32(frame: &[u8; FRAME_BYTES], at: usize) -> u32 {
    u32::from_le_bytes(frame[at..at + 4].try_into().unwrap())
}

fn valid_length(length: u16) -> bool {
    length as usize >= 1 && length as usize <= MAX_PAYLOAD_BYTES
}

impl Request {
    pub fn encode(&self) -> Result<[u8; FRAME_BYTES], ErrCode> {
        let mut frame = [0u8; FRAME_BYTES];
        match self {
            Request::Connect { address, port } => {
                frame[0] = CONNECT;
                frame[1..5].copy_from_slice(address);
                frame[5..7].copy_from_slice(&port.to_le_bytes());
            }
            Request::Send {
                conn,
                token,
                length,
            } => {
                if !valid_length(*length) {
                    return Err(ErrCode::Protocol);
                }
                frame[0] = SEND;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..9].copy_from_slice(&token.to_le_bytes());
                frame[9..11].copy_from_slice(&length.to_le_bytes());
            }
            Request::Recv { conn, max } => {
                if !valid_length(*max) {
                    return Err(ErrCode::Protocol);
                }
                frame[0] = RECV;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..7].copy_from_slice(&max.to_le_bytes());
            }
            Request::Close { conn } => {
                frame[0] = CLOSE;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
            }
            Request::Abort { conn } => {
                frame[0] = ABORT;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
            }
            Request::Listen { port } => {
                frame[0] = LISTEN;
                frame[1..3].copy_from_slice(&port.to_le_bytes());
            }
            Request::Accept { listener } => {
                frame[0] = ACCEPT;
                frame[1..5].copy_from_slice(&listener.to_le_bytes());
            }
            Request::Share { conn } => {
                frame[0] = SHARE;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
            }
            Request::Adopt { conn, ticket } => {
                frame[0] = ADOPT;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..9].copy_from_slice(&ticket.to_le_bytes());
            }
        }
        Ok(frame)
    }

    pub fn decode(frame: &[u8; FRAME_BYTES]) -> Result<Request, ErrCode> {
        match frame[0] {
            CONNECT => {
                zero_tail(frame, 7)?;
                Ok(Request::Connect {
                    address: frame[1..5].try_into().unwrap(),
                    port: read_u16(frame, 5),
                })
            }
            SEND => {
                zero_tail(frame, 11)?;
                let length = read_u16(frame, 9);
                if !valid_length(length) {
                    return Err(ErrCode::Protocol);
                }
                Ok(Request::Send {
                    conn: read_u32(frame, 1),
                    token: read_u32(frame, 5),
                    length,
                })
            }
            RECV => {
                zero_tail(frame, 7)?;
                let max = read_u16(frame, 5);
                if !valid_length(max) {
                    return Err(ErrCode::Protocol);
                }
                Ok(Request::Recv {
                    conn: read_u32(frame, 1),
                    max,
                })
            }
            CLOSE => {
                zero_tail(frame, 5)?;
                Ok(Request::Close {
                    conn: read_u32(frame, 1),
                })
            }
            ABORT => {
                zero_tail(frame, 5)?;
                Ok(Request::Abort {
                    conn: read_u32(frame, 1),
                })
            }
            LISTEN => {
                zero_tail(frame, 3)?;
                Ok(Request::Listen {
                    port: read_u16(frame, 1),
                })
            }
            ACCEPT => {
                zero_tail(frame, 5)?;
                Ok(Request::Accept {
                    listener: read_u32(frame, 1),
                })
            }
            SHARE => {
                zero_tail(frame, 5)?;
                Ok(Request::Share {
                    conn: read_u32(frame, 1),
                })
            }
            ADOPT => {
                zero_tail(frame, 9)?;
                Ok(Request::Adopt {
                    conn: read_u32(frame, 1),
                    ticket: read_u32(frame, 5),
                })
            }
            _ => Err(ErrCode::Protocol),
        }
    }
}

impl Reply {
    pub fn encode(&self) -> Result<[u8; FRAME_BYTES], ErrCode> {
        let mut frame = [0u8; FRAME_BYTES];
        match self {
            Reply::Connected { conn } => {
                frame[0] = REPLY_CONNECTED;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
            }
            Reply::Sent { conn, accepted } => {
                frame[0] = REPLY_SENT;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..7].copy_from_slice(&accepted.to_le_bytes());
            }
            Reply::Data {
                conn,
                token,
                length,
            } => {
                if *length == 0 {
                    if *token != 0 {
                        return Err(ErrCode::Protocol);
                    }
                } else if *token == 0 {
                    return Err(ErrCode::Protocol);
                }
                frame[0] = REPLY_DATA;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..9].copy_from_slice(&token.to_le_bytes());
                frame[9..11].copy_from_slice(&length.to_le_bytes());
            }
            Reply::Closed { conn, reason } => {
                frame[0] = REPLY_CLOSED;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5] = reason.code();
            }
            Reply::Ack { conn } => {
                frame[0] = REPLY_ACK;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
            }
            Reply::Err { code, conn } => {
                frame[0] = REPLY_ERR;
                frame[1] = code.code();
                frame[2..6].copy_from_slice(&conn.to_le_bytes());
            }
            Reply::Listening { listener } => {
                frame[0] = REPLY_LISTENING;
                frame[1..5].copy_from_slice(&listener.to_le_bytes());
            }
            Reply::Accepted {
                conn,
                address,
                port,
            } => {
                frame[0] = REPLY_ACCEPTED;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..9].copy_from_slice(address);
                frame[9..11].copy_from_slice(&port.to_le_bytes());
            }
            Reply::Shared { conn, ticket } => {
                frame[0] = REPLY_SHARED;
                frame[1..5].copy_from_slice(&conn.to_le_bytes());
                frame[5..9].copy_from_slice(&ticket.to_le_bytes());
            }
        }
        Ok(frame)
    }

    pub fn decode(frame: &[u8; FRAME_BYTES]) -> Result<Reply, ErrCode> {
        match frame[0] {
            REPLY_CONNECTED => {
                zero_tail(frame, 5)?;
                Ok(Reply::Connected {
                    conn: read_u32(frame, 1),
                })
            }
            REPLY_SENT => {
                zero_tail(frame, 7)?;
                Ok(Reply::Sent {
                    conn: read_u32(frame, 1),
                    accepted: read_u16(frame, 5),
                })
            }
            REPLY_DATA => {
                zero_tail(frame, 11)?;
                let length = read_u16(frame, 9);
                let token = read_u32(frame, 5);
                if length == 0 {
                    if token != 0 {
                        return Err(ErrCode::Protocol);
                    }
                } else if token == 0 {
                    return Err(ErrCode::Protocol);
                }
                Ok(Reply::Data { conn: read_u32(frame, 1), token, length })
            }
            REPLY_CLOSED => {
                zero_tail(frame, 6)?;
                Ok(Reply::Closed {
                    conn: read_u32(frame, 1),
                    reason: Reason::from_code(frame[5]),
                })
            }
            REPLY_ACK => {
                zero_tail(frame, 5)?;
                Ok(Reply::Ack {
                    conn: read_u32(frame, 1),
                })
            }
            REPLY_ERR => {
                zero_tail(frame, 6)?;
                Ok(Reply::Err {
                    code: ErrCode::from_code(frame[1]),
                    conn: read_u32(frame, 2),
                })
            }
            REPLY_LISTENING => {
                zero_tail(frame, 5)?;
                Ok(Reply::Listening {
                    listener: read_u32(frame, 1),
                })
            }
            REPLY_ACCEPTED => {
                zero_tail(frame, 11)?;
                Ok(Reply::Accepted {
                    conn: read_u32(frame, 1),
                    address: frame[5..9].try_into().unwrap(),
                    port: read_u16(frame, 9),
                })
            }
            REPLY_SHARED => {
                zero_tail(frame, 9)?;
                Ok(Reply::Shared {
                    conn: read_u32(frame, 1),
                    ticket: read_u32(frame, 5),
                })
            }
            _ => Err(ErrCode::Protocol),
        }
    }
}

pub fn encode_data_blob(chunks: &[&[u8]]) -> Vec<u8> {
    let mut blob = Vec::new();
    for chunk in chunks {
        blob.extend_from_slice(chunk);
    }
    blob
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADDR: [u8; IPV4_BYTES] = [10, 0, 2, 2];

    #[test]
    fn tag_constants_are_pinned_and_disjoint() {
        assert_eq!(CONNECT, 0x01);
        assert_eq!(SEND, 0x02);
        assert_eq!(RECV, 0x03);
        assert_eq!(CLOSE, 0x04);
        assert_eq!(ABORT, 0x05);
        assert_eq!(LISTEN, 0x06);
        assert_eq!(ACCEPT, 0x07);
        assert_eq!(SHARE, 0x08);
        assert_eq!(ADOPT, 0x09);
        assert_eq!(REPLY_CONNECTED, 0x10);
        assert_eq!(REPLY_SENT, 0x11);
        assert_eq!(REPLY_DATA, 0x12);
        assert_eq!(REPLY_CLOSED, 0x13);
        assert_eq!(REPLY_ACK, 0x14);
        assert_eq!(REPLY_ERR, 0x15);
        assert_eq!(REPLY_LISTENING, 0x16);
        assert_eq!(REPLY_ACCEPTED, 0x17);
        assert_eq!(REPLY_SHARED, 0x18);
        assert_eq!(LISTENER_BIT, 0x8000_0000);
        assert_eq!(FRAME_BYTES, 60);
        assert_eq!(MAX_PAYLOAD_BYTES, 4096);
        let requests = [
            CONNECT, SEND, RECV, CLOSE, ABORT, LISTEN, ACCEPT, SHARE, ADOPT,
        ];
        let replies = [
            REPLY_CONNECTED,
            REPLY_SENT,
            REPLY_DATA,
            REPLY_CLOSED,
            REPLY_ACK,
            REPLY_ERR,
            REPLY_LISTENING,
            REPLY_ACCEPTED,
            REPLY_SHARED,
        ];
        for tag in replies {
            assert!(!requests.contains(&tag), "tag {tag:#04x} collides");
        }
    }

    #[test]
    fn reason_and_error_codes_are_total_and_pinned() {
        for reason in [
            Reason::Local,
            Reason::Reset,
            Reason::Timeout,
            Reason::Refused,
            Reason::Unreachable,
        ] {
            assert_eq!(Reason::from_code(reason.code()), reason);
        }
        assert_eq!(Reason::from_code(99), Reason::Local);
        for code in [
            ErrCode::NotConfigured,
            ErrCode::TooManyConnections,
            ErrCode::BadConnection,
            ErrCode::Busy,
            ErrCode::Oversize,
            ErrCode::Protocol,
            ErrCode::PortInUse,
        ] {
            assert_eq!(ErrCode::from_code(code.code()), code);
        }
        assert_eq!(ErrCode::from_code(99), ErrCode::NotConfigured);
        assert_eq!(ErrCode::PortInUse.code(), 6);
    }

    #[test]
    fn request_frames_round_trip() {
        let cases = [
            Request::Connect {
                address: ADDR,
                port: 80,
            },
            Request::Connect {
                address: [0, 0, 0, 0],
                port: u16::MAX,
            },
            Request::Send {
                conn: 0x0102_0304,
                token: 0xdead_beef,
                length: 1,
            },
            Request::Send {
                conn: u32::MAX,
                token: 0,
                length: MAX_PAYLOAD_BYTES as u16,
            },
            Request::Recv {
                conn: 7,
                max: 1,
            },
            Request::Recv {
                conn: 8,
                max: MAX_PAYLOAD_BYTES as u16,
            },
            Request::Close { conn: 9 },
            Request::Abort { conn: 10 },
            Request::Listen { port: 8_080 },
            Request::Listen { port: u16::MAX },
            Request::Accept { listener: 11 },
            Request::Accept {
                listener: u32::MAX,
            },
            Request::Share { conn: 12 },
            Request::Adopt {
                conn: 13,
                ticket: 0x0102_0304,
            },
        ];
        for request in cases {
            let frame = request.encode().expect("request encodes");
            assert_eq!(Request::decode(&frame), Ok(request));
        }
    }

    #[test]
    fn reply_frames_round_trip() {
        let cases = [
            Reply::Connected { conn: 1 },
            Reply::Sent { conn: 2, accepted: 4096 },
            Reply::Data {
                conn: 3,
                token: 0xabcd,
                length: 100,
            },
            Reply::Data {
                conn: 4,
                token: 0,
                length: 0,
            },
            Reply::Closed {
                conn: 5,
                reason: Reason::Unreachable,
            },
            Reply::Ack { conn: 6 },
            Reply::Err {
                code: ErrCode::Busy,
                conn: 7,
            },
            Reply::Listening {
                listener: LISTENER_BIT | 3,
            },
            Reply::Accepted {
                conn: 8,
                address: ADDR,
                port: 8_080,
            },
            Reply::Shared {
                conn: 9,
                ticket: 0x0102_0304,
            },
        ];
        for reply in cases {
            let frame = reply.encode().expect("reply encodes");
            assert_eq!(Reply::decode(&frame), Ok(reply));
        }
    }

    #[test]
    fn frames_pin_field_offsets_and_zero_tails() {
        let frame = Request::Connect {
            address: ADDR,
            port: 80,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], CONNECT);
        assert_eq!(&frame[1..5], &ADDR);
        assert_eq!(&frame[5..7], &[80, 0]);
        assert!(frame[7..].iter().all(|byte| *byte == 0));

        let frame = Request::Send {
            conn: 0x0102_0304,
            token: 0xdead_beef,
            length: 300,
        }
        .encode()
        .unwrap();
        assert_eq!(&frame[1..5], &[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(&frame[5..9], &[0xef, 0xbe, 0xad, 0xde]);
        assert_eq!(&frame[9..11], &[44, 1]);
        assert!(frame[11..].iter().all(|byte| *byte == 0));

        let frame = Reply::Err {
            code: ErrCode::Oversize,
            conn: 0x0a0b_0c0d,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], REPLY_ERR);
        assert_eq!(frame[1], 4);
        assert_eq!(&frame[2..6], &[0x0d, 0x0c, 0x0b, 0x0a]);
        assert!(frame[6..].iter().all(|byte| *byte == 0));

        let frame = Request::Listen { port: 8_080 }.encode().unwrap();
        assert_eq!(frame[0], LISTEN);
        assert_eq!(&frame[1..3], &[0x90, 0x1f]);
        assert!(frame[3..].iter().all(|byte| *byte == 0));

        let frame = Request::Accept {
            listener: LISTENER_BIT | 0x0a0b_0c0d,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], ACCEPT);
        assert_eq!(&frame[1..5], &[0x0d, 0x0c, 0x0b, 0x8a]);
        assert!(frame[5..].iter().all(|byte| *byte == 0));

        let frame = Reply::Listening {
            listener: LISTENER_BIT | 7,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], REPLY_LISTENING);
        assert_eq!(&frame[1..5], &[7, 0, 0, 0x80]);
        assert!(frame[5..].iter().all(|byte| *byte == 0));

        let frame = Reply::Accepted {
            conn: 0x0102_0304,
            address: ADDR,
            port: 443,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], REPLY_ACCEPTED);
        assert_eq!(&frame[1..5], &[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(&frame[5..9], &ADDR);
        assert_eq!(&frame[9..11], &[0xbb, 0x01]);
        assert!(frame[11..].iter().all(|byte| *byte == 0));

        let frame = Request::Share { conn: 0x0102_0304 }.encode().unwrap();
        assert_eq!(frame[0], SHARE);
        assert_eq!(&frame[1..5], &[0x04, 0x03, 0x02, 0x01]);
        assert!(frame[5..].iter().all(|byte| *byte == 0));

        let frame = Request::Adopt {
            conn: 0x0102_0304,
            ticket: 0xdead_beef,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], ADOPT);
        assert_eq!(&frame[1..5], &[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(&frame[5..9], &[0xef, 0xbe, 0xad, 0xde]);
        assert!(frame[9..].iter().all(|byte| *byte == 0));

        let frame = Reply::Shared {
            conn: 0x0102_0304,
            ticket: 0xdead_beef,
        }
        .encode()
        .unwrap();
        assert_eq!(frame[0], REPLY_SHARED);
        assert_eq!(&frame[1..5], &[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(&frame[5..9], &[0xef, 0xbe, 0xad, 0xde]);
        assert!(frame[9..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn decode_refuses_dirty_tails_unknown_tags_and_bad_ranges() {
        let mut frame = Request::Recv { conn: 1, max: 10 }.encode().unwrap();
        frame[7] = 1;
        assert_eq!(Request::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Reply::Sent { conn: 1, accepted: 2 }.encode().unwrap();
        frame[7] = 1;
        assert_eq!(Reply::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Request::Listen { port: 80 }.encode().unwrap();
        frame[3] = 1;
        assert_eq!(Request::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Request::Accept { listener: 1 }.encode().unwrap();
        frame[5] = 1;
        assert_eq!(Request::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Reply::Listening { listener: 1 }.encode().unwrap();
        frame[5] = 1;
        assert_eq!(Reply::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Reply::Accepted {
            conn: 1,
            address: ADDR,
            port: 2,
        }
        .encode()
        .unwrap();
        frame[11] = 1;
        assert_eq!(Reply::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Request::Share { conn: 1 }.encode().unwrap();
        frame[5] = 1;
        assert_eq!(Request::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Request::Adopt {
            conn: 1,
            ticket: 2,
        }
        .encode()
        .unwrap();
        frame[9] = 1;
        assert_eq!(Request::decode(&frame), Err(ErrCode::Protocol));
        let mut frame = Reply::Shared {
            conn: 1,
            ticket: 2,
        }
        .encode()
        .unwrap();
        frame[9] = 1;
        assert_eq!(Reply::decode(&frame), Err(ErrCode::Protocol));
        for tag in [0u8, 0x0a, 0x0f, 0x19, 0xff] {
            let mut frame = [0u8; FRAME_BYTES];
            frame[0] = tag;
            assert_eq!(Request::decode(&frame), Err(ErrCode::Protocol));
            assert_eq!(Reply::decode(&frame), Err(ErrCode::Protocol));
        }
        for length in [0u16, MAX_PAYLOAD_BYTES as u16 + 1] {
            assert!(Request::Send {
                conn: 1,
                token: 2,
                length,
            }
            .encode()
            .is_err());
            assert!(Request::Recv { conn: 1, max: length }.encode().is_err());
        }
        assert!(Reply::Data {
            conn: 1,
            token: 5,
            length: 0,
        }
        .encode()
        .is_err());
        assert!(Reply::Data {
            conn: 1,
            token: 0,
            length: 3,
        }
        .encode()
        .is_err());
    }

    #[test]
    fn decode_never_panics_on_dirty_frames() {
        let seeds = [
            Request::Connect {
                address: ADDR,
                port: 80,
            }
            .encode()
            .unwrap(),
            Request::Send {
                conn: 1,
                token: 2,
                length: 11,
            }
            .encode()
            .unwrap(),
            Reply::Data {
                conn: 1,
                token: 2,
                length: 3,
            }
            .encode()
            .unwrap(),
            Reply::Err {
                code: ErrCode::Busy,
                conn: 4,
            }
            .encode()
            .unwrap(),
            Request::Share { conn: 5 }.encode().unwrap(),
            Request::Adopt {
                conn: 6,
                ticket: 7,
            }
            .encode()
            .unwrap(),
            Reply::Shared {
                conn: 8,
                ticket: 9,
            }
            .encode()
            .unwrap(),
        ];
        for seed in seeds {
            for byte_index in 0..11usize {
                for bit in 0..8 {
                    let mut mutated = seed;
                    mutated[byte_index] ^= 1 << bit;
                    let _ = Request::decode(&mutated);
                    let _ = Reply::decode(&mutated);
                }
            }
        }
    }
}
