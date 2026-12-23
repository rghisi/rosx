use crate::handle::UserConnectionHandle;
use crate::ipc::ReceivedMessage;
use crate::syscall::Syscall;
use input_protocol::wire;
use system::ipc::MESSAGE_PAYLOAD_BYTES;

const CONNECT_ATTEMPTS: usize = 50;
const CONNECT_RETRY_DELAY_MS: u64 = 100;

pub(crate) fn read_char() -> char {
    let Some(received) = transact(&wire::encode_read()) else {
        return '\0';
    };
    if wire::frame_tag(received.data()) != wire::TAG_KEY {
        return '\0';
    }
    wire::frame_char(received.data()).unwrap_or('\0')
}

pub(crate) fn try_read_char() -> Option<char> {
    let received = transact(&wire::encode_read_nowait())?;
    if wire::frame_tag(received.data()) != wire::TAG_KEY {
        return None;
    }
    wire::frame_char(received.data())
}

fn transact(request: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<ReceivedMessage> {
    let connection = connect()?;
    let received = exchange(connection, request);
    Syscall::ipc_disconnect(connection);
    received
}

fn connect() -> Option<UserConnectionHandle> {
    for _ in 0..CONNECT_ATTEMPTS {
        if let Ok(connection) = Syscall::ipc_connect(wire::SERVICE_NAME_INPUTD) {
            return Some(connection);
        }
        Syscall::sleep(CONNECT_RETRY_DELAY_MS);
    }
    None
}

fn exchange(
    connection: UserConnectionHandle,
    request: &[u8; MESSAGE_PAYLOAD_BYTES],
) -> Option<ReceivedMessage> {
    if Syscall::ipc_send(connection, request).is_err() {
        return None;
    }
    let future = Syscall::ipc_receive_message(connection)?;
    match Syscall::wait_for_message(future) {
        Ok(received) => Some(received),
        Err(_) => None,
    }
}
