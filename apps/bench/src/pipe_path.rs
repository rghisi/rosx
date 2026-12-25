use alloc::vec;
use core::cmp::min;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use system::ipc::decode_data_token;
use system::pipe::{
    END_WRITER, KPIPED_SERVICE_NAME, MAX_WRITE_INLINE, PipeId, PipeReply, RING_BYTES,
    decode_reply, encode_close_request, encode_create_request, encode_read_request,
    encode_write_bulk_request, encode_write_request,
};
use usrlib::ipc::Connection;
use usrlib::ipc::KernelTransport;
use usrlib::ipc::Retry;
use usrlib::ipc::Service;
use usrlib::ipc::read_data;
use usrlib::println;
use usrlib::syscall::Syscall;

const TOTAL_BYTES: usize = 1024 * 1024;
const CHUNK_BYTES: usize = RING_BYTES;
const ECHO_ROUNDS: usize = TOTAL_BYTES / CHUNK_BYTES;
const NO_PIPE: u32 = u32::MAX;

static DRAIN_PIPE: AtomicU32 = AtomicU32::new(NO_PIPE);
static DRAINED_BYTES: AtomicUsize = AtomicUsize::new(0);
static ECHO_SERVED: AtomicUsize = AtomicUsize::new(0);

pub fn run() {
    println!("bench.start suite=pipe_path total_bytes={TOTAL_BYTES}");
    pipe_phase("inline", MAX_WRITE_INLINE);
    pipe_phase("bulk", CHUNK_BYTES);
    echo_phase();
    println!("bench.done suite=pipe_path");
}

fn pipe_phase(shape: &'static str, chunk: usize) {
    let Some((id, connection)) = create_pipe() else {
        println!("bench.pipe shape={shape} result=no-pipe");
        return;
    };
    DRAIN_PIPE.store(id.raw(), Ordering::Relaxed);
    DRAINED_BYTES.store(0, Ordering::Relaxed);
    let Some(drain) = Syscall::spawn(drain_loop as *const () as usize) else {
        println!("bench.pipe shape={shape} result=no-task");
        return;
    };
    let buffer = vec![0u8; chunk];
    let bulk = chunk > MAX_WRITE_INLINE;
    let started = Syscall::now();
    let mut written = 0usize;
    while written < TOTAL_BYTES {
        let take = min(chunk, TOTAL_BYTES - written);
        let result = if bulk {
            write_bulk_chunk(&connection, id, &buffer[..take])
        } else {
            write_inline_chunk(&connection, id, &buffer[..take])
        };
        if result.is_err() {
            println!("bench.pipe shape={shape} result=write-failed written_bytes={written}");
            return;
        }
        written += take;
    }
    let _ = connection.notify(&encode_close_request(id, END_WRITER));
    Syscall::wait_future(drain);
    let elapsed_ms = Syscall::now().saturating_sub(started).max(1);
    let drained = DRAINED_BYTES.load(Ordering::Relaxed);
    let result = if drained == written {
        "ok"
    } else {
        "mismatch"
    };
    println!(
        "bench.pipe shape={shape} total_bytes={written} drained_bytes={drained} \
         elapsed_ms={elapsed_ms} bytes_per_ms={} result={result}",
        written as u64 / elapsed_ms
    );
}

fn echo_phase() {
    ECHO_SERVED.store(0, Ordering::Relaxed);
    let Some(listener) = Syscall::spawn(echo_loop as *const () as usize) else {
        println!("bench.ipc_bulk result=no-task");
        return;
    };
    let Some(connection) = connect_echo() else {
        println!("bench.ipc_bulk result=no-service");
        return;
    };
    let buffer = vec![0u8; CHUNK_BYTES];
    let started = Syscall::now();
    let mut moved = 0usize;
    for _ in 0..ECHO_ROUNDS {
        let Ok(object) = connection.attach(&buffer) else {
            break;
        };
        let mut frame = [0u8; system::ipc::MESSAGE_PAYLOAD_BYTES];
        frame[..4].copy_from_slice(&object.token().to_ne_bytes());
        if connection.call(&frame).is_err() {
            break;
        }
        drop(object);
        moved += CHUNK_BYTES;
    }
    let elapsed_ms = Syscall::now().saturating_sub(started).max(1);
    Syscall::wait_future(listener);
    let served = ECHO_SERVED.load(Ordering::Relaxed);
    let result = if moved == TOTAL_BYTES && served == ECHO_ROUNDS {
        "ok"
    } else {
        "mismatch"
    };
    println!(
        "bench.ipc_bulk chunk_bytes={CHUNK_BYTES} rounds={ECHO_ROUNDS} moved_bytes={moved} \
         served_bytes={} elapsed_ms={elapsed_ms} bytes_per_ms={} result={result}",
        served * CHUNK_BYTES,
        moved as u64 / elapsed_ms
    );
}

fn connect_echo() -> Option<Connection> {
    Connection::<KernelTransport>::connect_with("bulkecho", Retry::Attempts(100)).ok()
}

fn echo_loop() {
    let Ok(service) = Service::<KernelTransport>::bind("bulkecho", "echo") else {
        return;
    };
    while ECHO_SERVED.load(Ordering::Relaxed) < ECHO_ROUNDS {
        let Ok(request) = service.receive() else {
            continue;
        };
        let Ok(payload) = read_data(decode_data_token(request.data())) else {
            continue;
        };
        ECHO_SERVED.fetch_add(1, Ordering::Relaxed);
        let mut frame = [0u8; system::ipc::MESSAGE_PAYLOAD_BYTES];
        frame[..core::mem::size_of::<usize>()].copy_from_slice(&payload.len().to_ne_bytes());
        let _ = request.reply(&frame);
    }
}

fn create_pipe() -> Option<(PipeId, Connection)> {
    let connection = Connection::<KernelTransport>::connect_path(KPIPED_SERVICE_NAME).ok()?;
    let received = connection.call(&encode_create_request()).ok()?;
    match decode_reply(received.data()) {
        Some(PipeReply::Created { id }) => Some((id, connection)),
        _ => None,
    }
}

fn drain_loop() {
    let id = PipeId::from_raw(DRAIN_PIPE.load(Ordering::Relaxed));
    let Ok(connection) = Connection::<KernelTransport>::connect_path(KPIPED_SERVICE_NAME) else {
        return;
    };
    loop {
        let request = encode_read_request(id, CHUNK_BYTES as u16);
        let Ok(received) = connection.call(&request) else {
            return;
        };
        match decode_reply(received.data()) {
            Some(PipeReply::Data { bytes }) => {
                DRAINED_BYTES.fetch_add(bytes.len(), Ordering::Relaxed);
            }
            Some(PipeReply::DataBulk { token }) => {
                let Ok(payload) = read_data(token) else {
                    return;
                };
                DRAINED_BYTES.fetch_add(payload.len(), Ordering::Relaxed);
            }
            Some(PipeReply::Eof) | Some(PipeReply::Error { .. }) | None => return,
            Some(_) => return,
        }
    }
}

fn write_inline_chunk(
    connection: &Connection,
    id: PipeId,
    chunk: &[u8],
) -> Result<(), ()> {
    let mut offset = 0;
    while offset < chunk.len() {
        let request = encode_write_request(id, &chunk[offset..]).ok_or(())?;
        let count = transact(connection, &request)?;
        if count == 0 {
            return Err(());
        }
        offset += count as usize;
    }
    Ok(())
}

fn write_bulk_chunk(
    connection: &Connection,
    id: PipeId,
    chunk: &[u8],
) -> Result<(), ()> {
    let mut offset = 0;
    while offset < chunk.len() {
        let object = connection.attach(&chunk[offset..]).map_err(|_| ())?;
        let request = encode_write_bulk_request(id, object.token());
        let count = transact(connection, &request)?;
        drop(object);
        if count == 0 {
            return Err(());
        }
        offset += count as usize;
    }
    Ok(())
}

fn transact(
    connection: &Connection,
    request: &[u8; system::ipc::MESSAGE_PAYLOAD_BYTES],
) -> Result<u16, ()> {
    let received = connection.call(request).map_err(|_| ())?;
    match decode_reply(received.data()) {
        Some(PipeReply::Wrote { count }) => Ok(count),
        _ => Err(()),
    }
}
