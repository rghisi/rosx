use crate::arch;
use crate::error::IpcSendError;
use crate::handle::{UserConnectionHandle, UserDataHandle};
use crate::syscall::Syscall;
use alloc::fmt;
use core::cmp::min;
use core::sync::atomic::{AtomicU32, Ordering};
use system::ipc::MESSAGE_PAYLOAD_BYTES;
use system::pipe::{
    END_READER, END_WRITER, ERROR_BROKEN_PIPE, ERROR_BUSY, ERROR_NO_SUCH_PIPE, KPIPED_SERVICE_NAME,
    MAX_DATA_INLINE, MAX_WRITE_INLINE, Marker, PipeId, PipeReply, RING_BYTES, decode_reply,
    encode_close_request, encode_read_request, encode_write_bulk_request, encode_write_request,
};
use system::syscall_numbers::SyscallNum;

const NO_PIPE: u32 = u32::MAX;

static STDIN_PIPE: AtomicU32 = AtomicU32::new(NO_PIPE);
static STDOUT_PIPE: AtomicU32 = AtomicU32::new(NO_PIPE);

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum StdioError {
    BrokenPipe,
    Transport,
    Protocol,
    ConsoleStdin,
}

#[derive(Debug, Copy, Clone)]
pub(crate) enum Reply {
    Wrote(u16),
    Data([u8; MAX_DATA_INLINE], usize),
    DataBulk(u32),
    Eof,
    Error(u8),
    NotAccepted,
}

pub(crate) trait Transport {
    fn connect(&mut self) -> Result<(), StdioError>;
    fn transact(&mut self, request: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Result<Reply, StdioError>;
    fn store_bulk(&mut self, bytes: &[u8]) -> Result<u32, StdioError>;
    fn drop_bulk(&mut self, token: u32);
    fn wait(&mut self, attempt: u32);
    fn read_bulk(&mut self, token: u32, buf: &mut [u8]) -> Result<usize, StdioError>;
}

fn backoff_ms(attempt: u32) -> u64 {
    match attempt {
        0 => 0,
        n => 1 << min(n - 1, 3),
    }
}

fn pause(attempt: u32) {
    match backoff_ms(attempt) {
        0 => Syscall::task_yield(),
        ms => Syscall::sleep(ms),
    }
}

pub(crate) fn write_bytes(
    transport: &mut impl Transport,
    id: u32,
    bytes: &[u8],
) -> Result<(), StdioError> {
    transport.connect()?;
    let mut offset = 0;
    let mut attempt = 0;
    while offset < bytes.len() {
        let rest = &bytes[offset..];
        let reply = if rest.len() <= MAX_WRITE_INLINE {
            let request =
                encode_write_request(PipeId::from_raw(id), rest).ok_or(StdioError::Protocol)?;
            transport.transact(&request)?
        } else {
            let token = transport.store_bulk(&rest[..min(rest.len(), RING_BYTES)])?;
            let request = encode_write_bulk_request(PipeId::from_raw(id), token);
            let reply = transport.transact(&request);
            transport.drop_bulk(token);
            reply?
        };
        match reply {
            Reply::NotAccepted | Reply::Error(ERROR_BUSY) => {
                transport.wait(attempt);
                attempt = attempt.saturating_add(1);
            }
            Reply::Wrote(count) => {
                if count == 0 {
                    return Err(StdioError::Protocol);
                }
                offset += count as usize;
                attempt = 0;
            }
            Reply::Error(code) if code == ERROR_BROKEN_PIPE || code == ERROR_NO_SUCH_PIPE => {
                return Err(StdioError::BrokenPipe)
            }
            Reply::Error(_) => return Err(StdioError::Protocol),
            Reply::Data(..) | Reply::DataBulk(_) | Reply::Eof => {
                return Err(StdioError::Protocol)
            }
        }
    }
    Ok(())
}

pub(crate) fn read_bytes(
    transport: &mut impl Transport,
    id: u32,
    buf: &mut [u8],
) -> Result<usize, StdioError> {
    transport.connect()?;
    let request = encode_read_request(PipeId::from_raw(id), min(buf.len(), RING_BYTES) as u16);
    let mut attempt = 0;
    let reply = loop {
        match transport.transact(&request)? {
            Reply::NotAccepted => {
                transport.wait(attempt);
                attempt = attempt.saturating_add(1);
            }
            reply => break reply,
        }
    };
    match reply {
        Reply::Data(bytes, len) => {
            buf[..len].copy_from_slice(&bytes[..len]);
            Ok(len)
        }
        Reply::DataBulk(token) => {
            let read = transport.read_bulk(token, buf);
            transport.drop_bulk(token);
            read
        }
        Reply::Eof => Ok(0),
        Reply::Error(code) if code == ERROR_BROKEN_PIPE || code == ERROR_NO_SUCH_PIPE => {
            Err(StdioError::BrokenPipe)
        }
        Reply::Error(_) | Reply::Wrote(_) | Reply::NotAccepted => Err(StdioError::Protocol),
    }
}

fn to_reply(reply: PipeReply<'_>) -> Option<Reply> {
    match reply {
        PipeReply::Created { .. } => None,
        PipeReply::Wrote { count } => Some(Reply::Wrote(count)),
        PipeReply::Data { bytes } => {
            let mut packed = [0u8; MAX_DATA_INLINE];
            packed[..bytes.len()].copy_from_slice(bytes);
            Some(Reply::Data(packed, bytes.len()))
        }
        PipeReply::DataBulk { token } => Some(Reply::DataBulk(token)),
        PipeReply::Eof => Some(Reply::Eof),
        PipeReply::Error { code } => Some(Reply::Error(code)),
    }
}

struct KernelTransport {
    connection: Option<UserConnectionHandle>,
}

impl KernelTransport {
    fn close(&mut self) {
        if let Some(connection) = self.connection.take() {
            Syscall::ipc_disconnect(connection);
        }
    }
}

impl Transport for KernelTransport {
    fn connect(&mut self) -> Result<(), StdioError> {
        if self.connection.is_none() {
            self.connection = Some(
                Syscall::ipc_connect(KPIPED_SERVICE_NAME).map_err(|_| StdioError::Transport)?,
            );
        }
        Ok(())
    }

    fn transact(&mut self, request: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Result<Reply, StdioError> {
        self.connect()?;
        let connection = self.connection.ok_or(StdioError::Transport)?;
        match Syscall::ipc_send(connection, request) {
            Ok(()) => {}
            Err(IpcSendError::ConnectionCongested) => return Ok(Reply::NotAccepted),
            Err(_) => return Err(StdioError::Transport),
        }
        let future = Syscall::ipc_receive_message(connection).ok_or(StdioError::Transport)?;
        let received =
            Syscall::wait_for_message(future).map_err(|_| StdioError::Transport)?;
        decode_reply(received.data())
            .and_then(to_reply)
            .ok_or(StdioError::Protocol)
    }

    fn wait(&mut self, attempt: u32) {
        pause(attempt);
    }

    fn store_bulk(&mut self, bytes: &[u8]) -> Result<u32, StdioError> {
        self.connect()?;
        let connection = self.connection.ok_or(StdioError::Transport)?;
        let handle =
            Syscall::ipc_data_write(connection, bytes).map_err(|_| StdioError::Transport)?;
        let token = handle.value() as u32;
        core::mem::forget(handle);
        Ok(token)
    }

    fn drop_bulk(&mut self, token: u32) {
        if let Some(mut handle) = UserDataHandle::from_token(token as usize) {
            let _ = handle.release();
        }
    }

    fn read_bulk(&mut self, token: u32, buf: &mut [u8]) -> Result<usize, StdioError> {
        Syscall::ipc_data_read(token as usize, buf).map_err(|_| StdioError::Transport)
    }
}

pub fn init(marker: Marker) {
    if let Some(id) = marker.stdin {
        STDIN_PIPE.store(id.raw(), Ordering::Relaxed);
    }
    if let Some(id) = marker.stdout {
        STDOUT_PIPE.store(id.raw(), Ordering::Relaxed);
    }
}

pub fn print(args: fmt::Arguments) {
    let id = STDOUT_PIPE.load(Ordering::Relaxed);
    if id == NO_PIPE {
        Syscall::print(args);
        return;
    }
    let text = alloc::fmt::format(args);
    let mut transport = KernelTransport { connection: None };
    let _ = write_bytes(&mut transport, id, text.as_bytes());
    transport.close();
}

pub fn write(bytes: &[u8]) {
    let id = STDOUT_PIPE.load(Ordering::Relaxed);
    if id == NO_PIPE {
        if !bytes.is_empty() {
            arch::raw_syscall(
                SyscallNum::Print as usize,
                bytes.as_ptr() as usize,
                bytes.len(),
                0,
                0,
            );
        }
        return;
    }
    let mut transport = KernelTransport { connection: None };
    let _ = write_bytes(&mut transport, id, bytes);
    transport.close();
}

pub fn read(buf: &mut [u8]) -> Result<usize, StdioError> {
    let id = STDIN_PIPE.load(Ordering::Relaxed);
    if id == NO_PIPE {
        return Err(StdioError::ConsoleStdin);
    }
    let mut transport = KernelTransport { connection: None };
    let result = read_bytes(&mut transport, id, buf);
    transport.close();
    result
}

pub fn stdin_is_console() -> bool {
    STDIN_PIPE.load(Ordering::Relaxed) == NO_PIPE
}

pub fn detach() {
    close_end(&STDIN_PIPE, END_READER);
    close_end(&STDOUT_PIPE, END_WRITER);
}

fn close_end(pipe: &AtomicU32, end: u8) {
    let id = pipe.swap(NO_PIPE, Ordering::Relaxed);
    if id == NO_PIPE {
        return;
    }
    if let Ok(connection) = Syscall::ipc_connect(KPIPED_SERVICE_NAME) {
        let request = encode_close_request(PipeId::from_raw(id), end);
        let mut attempt = 0;
        while let Err(IpcSendError::ConnectionCongested) =
            Syscall::ipc_send(connection, &request)
        {
            pause(attempt);
            attempt = attempt.saturating_add(1);
        }
        Syscall::ipc_disconnect(connection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::VecDeque;
    use alloc::vec;
    use system::pipe::{PipeRequest, decode_request};

    struct Fake {
        queued: VecDeque<Reply>,
        requests: Vec<[u8; MESSAGE_PAYLOAD_BYTES]>,
        stored: Vec<Vec<u8>>,
        dropped: Vec<u32>,
        bulk_reads: Vec<(u32, usize)>,
        bulk_fill: Vec<u8>,
        connects: usize,
        connect_fails: bool,
        next_token: u32,
        waits: Vec<u32>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                queued: VecDeque::new(),
                requests: Vec::new(),
                stored: Vec::new(),
                dropped: Vec::new(),
                bulk_reads: Vec::new(),
                bulk_fill: Vec::new(),
                connects: 0,
                connect_fails: false,
                next_token: 0x10,
                waits: Vec::new(),
            }
        }
    }

    impl Transport for Fake {
        fn connect(&mut self) -> Result<(), StdioError> {
            self.connects += 1;
            if self.connect_fails {
                Err(StdioError::Transport)
            } else {
                Ok(())
            }
        }

        fn transact(&mut self, request: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Result<Reply, StdioError> {
            self.requests.push(*request);
            self.queued.pop_front().ok_or(StdioError::Protocol)
        }

        fn store_bulk(&mut self, bytes: &[u8]) -> Result<u32, StdioError> {
            self.stored.push(bytes.to_vec());
            let token = self.next_token;
            self.next_token += 1;
            Ok(token)
        }

        fn wait(&mut self, attempt: u32) {
            self.waits.push(attempt);
        }

        fn drop_bulk(&mut self, token: u32) {
            self.dropped.push(token);
        }

        fn read_bulk(&mut self, token: u32, buf: &mut [u8]) -> Result<usize, StdioError> {
            self.bulk_reads.push((token, buf.len()));
            let len = min(self.bulk_fill.len(), buf.len());
            buf[..len].copy_from_slice(&self.bulk_fill[..len]);
            Ok(len)
        }
    }

    const ID: u32 = 0x0000_0101;

    #[test]
    fn a_short_write_travels_as_one_inline_request() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Wrote(6));
        assert_eq!(write_bytes(&mut fake, ID, b"hello\n"), Ok(()));
        assert_eq!(fake.connects, 1);
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(
            decode_request(&fake.requests[0]),
            Some(PipeRequest::Write {
                id: PipeId::from_raw(ID),
                bytes: b"hello\n"
            })
        );
        assert!(fake.stored.is_empty());
        assert!(fake.dropped.is_empty());
    }

    #[test]
    fn the_inline_limit_switches_the_write_to_a_bulk_request() {
        let mut fake = Fake::new();
        let bytes = vec![b'x'; MAX_WRITE_INLINE + 1];
        fake.queued.push_back(Reply::Wrote(bytes.len() as u16));
        assert_eq!(write_bytes(&mut fake, ID, &bytes), Ok(()));
        assert_eq!(fake.stored.len(), 1);
        assert_eq!(fake.stored[0], bytes);
        assert_eq!(fake.dropped, vec![0x10]);
        assert_eq!(
            decode_request(&fake.requests[0]),
            Some(PipeRequest::WriteBulk {
                id: PipeId::from_raw(ID),
                token: 0x10
            })
        );
    }

    #[test]
    fn a_large_write_is_split_into_ring_sized_bulk_objects() {
        let mut fake = Fake::new();
        let bytes = vec![b'w'; 70000];
        for _ in 0..17 {
            fake.queued.push_back(Reply::Wrote(4096));
        }
        fake.queued.push_back(Reply::Wrote(368));
        assert_eq!(write_bytes(&mut fake, ID, &bytes), Ok(()));
        assert_eq!(fake.stored.len(), 18);
        assert!(
            fake.stored
                .iter()
                .all(|object| object.len() <= RING_BYTES),
            "no bulk object may exceed one ring's worth of bytes"
        );
        assert_eq!(fake.stored[0].len(), RING_BYTES);
        assert_eq!(fake.stored[17].len(), 368);
        assert_eq!(fake.dropped.len(), fake.stored.len());
    }

    #[test]
    fn a_partial_wrote_loops_an_inline_write_over_the_remainder() {
        let mut fake = Fake::new();
        let bytes = vec![b'y'; MAX_WRITE_INLINE];
        fake.queued.push_back(Reply::Wrote(20));
        fake.queued.push_back(Reply::Wrote((bytes.len() - 20) as u16));
        assert_eq!(write_bytes(&mut fake, ID, &bytes), Ok(()));
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(
            decode_request(&fake.requests[1]),
            Some(PipeRequest::Write {
                id: PipeId::from_raw(ID),
                bytes: &bytes[20..]
            })
        );
        assert!(fake.stored.is_empty());
    }

    #[test]
    fn a_partial_wrote_loops_a_bulk_write_over_the_remainder() {
        let mut fake = Fake::new();
        let bytes = vec![b'z'; 120];
        fake.queued.push_back(Reply::Wrote(50));
        fake.queued.push_back(Reply::Wrote(70));
        assert_eq!(write_bytes(&mut fake, ID, &bytes), Ok(()));
        assert_eq!(fake.stored.len(), 2);
        assert_eq!(fake.stored[0].len(), 120);
        assert_eq!(fake.stored[1], bytes[50..]);
        assert_eq!(fake.dropped, vec![0x10, 0x11]);
    }

    #[test]
    fn a_busy_write_is_sent_again() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Error(ERROR_BUSY));
        fake.queued.push_back(Reply::Wrote(6));
        assert_eq!(write_bytes(&mut fake, ID, b"hello\n"), Ok(()));
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(fake.requests[0], fake.requests[1]);
    }

    #[test]
    fn a_send_that_was_not_accepted_is_sent_again() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::NotAccepted);
        fake.queued.push_back(Reply::Wrote(6));
        assert_eq!(write_bytes(&mut fake, ID, b"hello\n"), Ok(()));
        assert_eq!(fake.requests.len(), 2);
        assert_eq!(fake.requests[0], fake.requests[1]);
    }

    #[test]
    fn a_busy_bulk_write_stores_and_releases_the_bytes_on_each_attempt() {
        let mut fake = Fake::new();
        let bytes = vec![b'z'; 120];
        fake.queued.push_back(Reply::Error(ERROR_BUSY));
        fake.queued.push_back(Reply::Wrote(120));
        assert_eq!(write_bytes(&mut fake, ID, &bytes), Ok(()));
        assert_eq!(fake.stored, vec![bytes.clone(), bytes]);
        assert_eq!(fake.dropped, vec![0x10, 0x11]);
    }

    #[test]
    fn the_attempt_count_starts_again_after_progress() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Error(ERROR_BUSY));
        fake.queued.push_back(Reply::Error(ERROR_BUSY));
        fake.queued.push_back(Reply::Wrote(1));
        fake.queued.push_back(Reply::Error(ERROR_BUSY));
        fake.queued.push_back(Reply::Wrote(1));
        assert_eq!(write_bytes(&mut fake, ID, b"hi"), Ok(()));
        assert_eq!(fake.waits, vec![0, 1, 0]);
    }

    #[test]
    fn a_broken_pipe_after_busy_ends_the_write() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Error(ERROR_BUSY));
        fake.queued.push_back(Reply::Error(ERROR_BROKEN_PIPE));
        assert_eq!(
            write_bytes(&mut fake, ID, b"hi"),
            Err(StdioError::BrokenPipe)
        );
        assert_eq!(fake.waits, vec![0]);
    }

    #[test]
    fn a_read_that_was_not_accepted_is_sent_again() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::NotAccepted);
        fake.queued.push_back(Reply::Data([b'q'; MAX_DATA_INLINE], 1));
        let mut buf = [0u8; 8];
        assert_eq!(read_bytes(&mut fake, ID, &mut buf), Ok(1));
        assert_eq!(fake.requests.len(), 2);
    }

    #[test]
    fn the_backoff_grows_to_its_limit() {
        let waits: Vec<u64> = (0..7).map(backoff_ms).collect();
        assert_eq!(waits, vec![0, 1, 2, 4, 8, 8, 8]);
    }

    #[test]
    fn a_broken_or_gone_pipe_ends_the_write_loop_as_broken() {
        for code in [ERROR_BROKEN_PIPE, ERROR_NO_SUCH_PIPE] {
            let mut fake = Fake::new();
            fake.queued.push_back(Reply::Error(code));
            assert_eq!(
                write_bytes(&mut fake, ID, b"hi"),
                Err(StdioError::BrokenPipe)
            );
            assert_eq!(fake.requests.len(), 1);
        }
    }

    #[test]
    fn a_zero_count_reply_is_a_protocol_error_not_an_endless_loop() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Wrote(0));
        assert_eq!(write_bytes(&mut fake, ID, b"hi"), Err(StdioError::Protocol));
    }

    #[test]
    fn an_unexpected_reply_is_a_protocol_error() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Wrote(1));
        let mut buf = [0u8; 8];
        assert_eq!(read_bytes(&mut fake, ID, &mut buf), Err(StdioError::Protocol));

        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Data([b'q'; MAX_DATA_INLINE], 1));
        assert_eq!(write_bytes(&mut fake, ID, b"hi"), Err(StdioError::Protocol));
    }

    #[test]
    fn a_data_reply_copies_into_the_read_buffer() {
        let mut fake = Fake::new();
        let mut packed = [0u8; MAX_DATA_INLINE];
        packed[..5].copy_from_slice(b"hello");
        fake.queued.push_back(Reply::Data(packed, 5));
        let mut buf = [0xFFu8; 16];
        assert_eq!(read_bytes(&mut fake, ID, &mut buf), Ok(5));
        assert_eq!(&buf[..5], b"hello");
        assert_eq!(buf[5], 0xFF);
    }

    #[test]
    fn a_bulk_reply_is_read_through_the_data_object() {
        let mut fake = Fake::new();
        fake.bulk_fill = b"bulk payload".to_vec();
        fake.queued.push_back(Reply::DataBulk(0x77));
        let mut buf = [0u8; 32];
        assert_eq!(read_bytes(&mut fake, ID, &mut buf), Ok(12));
        assert_eq!(&buf[..12], b"bulk payload");
        assert_eq!(fake.bulk_reads, vec![(0x77, 32)]);
        assert_eq!(
            fake.dropped,
            vec![0x77],
            "the reader must release the bulk object it read"
        );
    }

    #[test]
    fn eof_reads_as_zero_bytes() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Eof);
        let mut buf = [0u8; 8];
        assert_eq!(read_bytes(&mut fake, ID, &mut buf), Ok(0));
    }

    #[test]
    fn a_failed_connect_stops_before_any_request() {
        let mut fake = Fake::new();
        fake.connect_fails = true;
        assert_eq!(
            write_bytes(&mut fake, ID, b"hi"),
            Err(StdioError::Transport)
        );
        let mut buf = [0u8; 8];
        assert_eq!(read_bytes(&mut fake, ID, &mut buf), Err(StdioError::Transport));
        assert!(fake.requests.is_empty());
        assert!(fake.stored.is_empty());
    }

    #[test]
    fn the_read_request_carries_the_pipe_id_and_a_capped_max() {
        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Eof);
        let mut small = [0u8; 16];
        assert_eq!(read_bytes(&mut fake, ID, &mut small), Ok(0));
        assert_eq!(
            decode_request(&fake.requests[0]),
            Some(PipeRequest::Read {
                id: PipeId::from_raw(ID),
                max: 16
            })
        );

        let mut fake = Fake::new();
        fake.queued.push_back(Reply::Eof);
        let mut large = vec![0u8; RING_BYTES + 64];
        assert_eq!(read_bytes(&mut fake, ID, &mut large), Ok(0));
        assert_eq!(
            decode_request(&fake.requests[0]),
            Some(PipeRequest::Read {
                id: PipeId::from_raw(ID),
                max: RING_BYTES as u16
            })
        );
    }

    #[test]
    fn console_stdin_is_reported_without_touching_the_pipe() {
        assert!(stdin_is_console());
        let mut buf = [0u8; 8];
        assert_eq!(read(&mut buf), Err(StdioError::ConsoleStdin));
    }
}
