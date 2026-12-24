use crate::ipc::{Connection, KernelTransport, Message, Retry};
use input_protocol::wire;
use system::ipc::MESSAGE_PAYLOAD_BYTES;

const CONNECT_ATTEMPTS: u32 = 50;

pub(crate) fn read_char() -> char {
    let Some(message) = transact(&wire::encode_read()) else {
        return '\0';
    };
    if wire::frame_tag(message.data()) != wire::TAG_KEY {
        return '\0';
    }
    wire::frame_char(message.data()).unwrap_or('\0')
}

pub(crate) fn try_read_char() -> Option<char> {
    let message = transact(&wire::encode_read_nowait())?;
    if wire::frame_tag(message.data()) != wire::TAG_KEY {
        return None;
    }
    wire::frame_char(message.data())
}

fn transact(request: &[u8; MESSAGE_PAYLOAD_BYTES]) -> Option<Message> {
    let connection = Connection::<KernelTransport>::connect_path_with(
        wire::SERVICE_NAME_INPUTD,
        Retry::Attempts(CONNECT_ATTEMPTS),
    )
    .ok()?;
    connection.call(request).ok()
}
