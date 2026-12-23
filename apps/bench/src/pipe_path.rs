use alloc::vec;
use core::cmp::min;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use system::pipe::{
    END_WRITER, KPIPED_SERVICE_NAME, MAX_WRITE_INLINE, PipeId, PipeReply, RING_BYTES,
    decode_reply, encode_close_request, encode_create_request, encode_read_request,
    encode_write_bulk_request, encode_write_request,
};
use usrlib::handle::{UserConnectionHandle, UserDataHandle};
use usrlib::ipc::{ipc_send_value, receive_data};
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
            write_bulk_chunk(connection, id, &buffer[..take])
        } else {
            write_inline_chunk(connection, id, &buffer[..take])
        };
        if result.is_err() {
            println!("bench.pipe shape={shape} result=write-failed written_bytes={written}");
            return;
        }
        written += take;
    }
    let _ = Syscall::ipc_send(connection, &encode_close_request(id, END_WRITER));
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
        let Ok(mut handle) = usrlib::ipc::send_data(connection, &buffer) else {
            break;
        };
        match Syscall::ipc_receive_message(connection) {
            Some(future) => match Syscall::wait_for_message(future) {
                Ok(_) => {}
                Err(_) => {
                    let _ = handle.release();
                    break;
                }
            },
            None => {
                let _ = handle.release();
                break;
            }
        }
        let _ = handle.release();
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

fn connect_echo() -> Option<UserConnectionHandle> {
    for _ in 0..100 {
        if let Ok(connection) = Syscall::ipc_connect("BULKECHO") {
            return Some(connection);
        }
        Syscall::sleep(10);
    }
    None
}

fn echo_loop() {
    let Ok(binding) = Syscall::ipc_bind("BULKECHO") else {
        return;
    };
    while ECHO_SERVED.load(Ordering::Relaxed) < ECHO_ROUNDS {
        let Some(future) = Syscall::ipc_accept_message(binding) else {
            return;
        };
        let Ok(received) = Syscall::wait_for_message(future) else {
            continue;
        };
        if let Ok(payload) = receive_data(&received) {
            ECHO_SERVED.fetch_add(1, Ordering::Relaxed);
            if let Some(connection) = received.connection() {
                let _ = ipc_send_value(connection, payload.len());
            }
        }
    }
}

fn create_pipe() -> Option<(PipeId, UserConnectionHandle)> {
    let connection = Syscall::ipc_connect(KPIPED_SERVICE_NAME).ok()?;
    if Syscall::ipc_send(connection, &encode_create_request()).is_err() {
        return None;
    }
    let future = Syscall::ipc_receive_message(connection)?;
    let received = Syscall::wait_for_message(future).ok()?;
    match decode_reply(received.data()) {
        Some(PipeReply::Created { id }) => Some((id, connection)),
        _ => None,
    }
}

fn drain_loop() {
    let id = PipeId::from_raw(DRAIN_PIPE.load(Ordering::Relaxed));
    let Ok(connection) = Syscall::ipc_connect(KPIPED_SERVICE_NAME) else {
        return;
    };
    let mut buffer = vec![0u8; CHUNK_BYTES];
    loop {
        if Syscall::ipc_send(connection, &encode_read_request(id, buffer.len() as u16)).is_err() {
            return;
        }
        let Some(future) = Syscall::ipc_receive_message(connection) else {
            return;
        };
        let Ok(received) = Syscall::wait_for_message(future) else {
            return;
        };
        match decode_reply(received.data()) {
            Some(PipeReply::Data { bytes }) => {
                DRAINED_BYTES.fetch_add(bytes.len(), Ordering::Relaxed);
            }
            Some(PipeReply::DataBulk { token }) => {
                let Ok(len) = Syscall::ipc_data_read(token as usize, &mut buffer) else {
                    return;
                };
                drop_bulk(token);
                DRAINED_BYTES.fetch_add(len, Ordering::Relaxed);
            }
            Some(PipeReply::Eof) | Some(PipeReply::Error { .. }) | None => return,
            Some(_) => return,
        }
    }
}

fn write_inline_chunk(
    connection: UserConnectionHandle,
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
    connection: UserConnectionHandle,
    id: PipeId,
    chunk: &[u8],
) -> Result<(), ()> {
    let mut offset = 0;
    while offset < chunk.len() {
        let token = store_bulk(connection, &chunk[offset..])?;
        let request = encode_write_bulk_request(id, token);
        let result = match Syscall::ipc_send(connection, &request) {
            Ok(()) => wait_wrote(connection),
            Err(_) => Err(()),
        };
        drop_bulk(token);
        let count = result?;
        if count == 0 {
            return Err(());
        }
        offset += count as usize;
    }
    Ok(())
}

fn transact(
    connection: UserConnectionHandle,
    request: &[u8; system::ipc::MESSAGE_PAYLOAD_BYTES],
) -> Result<u16, ()> {
    if Syscall::ipc_send(connection, request).is_err() {
        return Err(());
    }
    wait_wrote(connection)
}

fn wait_wrote(connection: UserConnectionHandle) -> Result<u16, ()> {
    let future = Syscall::ipc_receive_message(connection).ok_or(())?;
    let received = Syscall::wait_for_message(future).map_err(|_| ())?;
    match decode_reply(received.data()) {
        Some(PipeReply::Wrote { count }) => Ok(count),
        _ => Err(()),
    }
}

fn store_bulk(connection: UserConnectionHandle, bytes: &[u8]) -> Result<u32, ()> {
    let handle = Syscall::ipc_data_write(connection, bytes).map_err(|_| ())?;
    let token = handle.value() as u32;
    core::mem::forget(handle);
    Ok(token)
}

fn drop_bulk(token: u32) {
    if let Some(mut handle) = UserDataHandle::from_token(token as usize) {
        let _ = handle.release();
    }
}


