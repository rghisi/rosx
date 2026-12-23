use super::user_memory::{UserAddr, UserMemory};
use alloc::vec;
use crate::handle::{FutureHandle, IpcBindingHandle, IpcConnectionHandle, IpcDataHandle};
use crate::ipc::data_manager::MAX_DATA_BYTES;
use system::error::ErrorCode;
use system::ipc::Message;
use system::syscall_numbers::SyscallNum;

use super::Decoded;
pub(crate) trait IpcHost {
    fn connect(&self, service: &str) -> Result<IpcConnectionHandle, ErrorCode>;

    fn disconnect(&self, connection: IpcConnectionHandle);

    fn bind(&self, service: &str) -> Result<IpcBindingHandle, ErrorCode>;

    fn send_message(&self, envelope: &Message) -> Result<(), ErrorCode>;

    fn receive(&self, connection: IpcConnectionHandle) -> Option<FutureHandle>;

    fn accept(&self, binding: IpcBindingHandle) -> Option<FutureHandle>;

    fn write_data(&self, connection: IpcConnectionHandle, payload: &[u8]) -> Result<IpcDataHandle, ErrorCode>;

    fn read_data(&self, token: IpcDataHandle, destination: &mut [u8]) -> Result<usize, ErrorCode>;

    fn release_data(&self, token: IpcDataHandle) -> Result<(), ErrorCode>;

    fn list_classes(&self, buffer: &mut [u8]) -> usize;

    fn list_services(&self, class: &str, buffer: &mut [u8]) -> usize;
}

pub(crate) enum Request {
    Connect {
        name_ptr: UserAddr,
    },
    Disconnect {
        connection: IpcConnectionHandle,
    },
    Bind {
        name_ptr: UserAddr,
    },
    SendMessage {
        envelope_ptr: UserAddr,
    },
    Receive {
        connection: IpcConnectionHandle,
    },
    Accept {
        binding: IpcBindingHandle,
    },
    WriteData {
        connection: IpcConnectionHandle,
        src_ptr: UserAddr,
        len: usize,
    },
    ReadData {
        token: IpcDataHandle,
        dst_ptr: UserAddr,
        len: usize,
    },
    ReleaseData {
        token: IpcDataHandle,
    },
    ListClasses {
        buf_ptr: UserAddr,
        buf_len: usize,
    },
    ListServices {
        class_ptr: UserAddr,
        buf_ptr: UserAddr,
        buf_len: usize,
    },
}


pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, arg3: usize) -> Decoded<Request> {
    match request {
        SyscallNum::IpcConnect => Decoded::Request(Request::Connect { name_ptr: UserAddr(arg1) }),
        SyscallNum::IpcDisconnect => match IpcConnectionHandle::from_packed(arg1) {
            Some(connection) => Decoded::Request(Request::Disconnect { connection }),
            None => Decoded::Reply(0),
        },
        SyscallNum::IpcBind => Decoded::Request(Request::Bind { name_ptr: UserAddr(arg1) }),
        SyscallNum::IpcSendMessage => Decoded::Request(Request::SendMessage { envelope_ptr: UserAddr(arg1) }),
        SyscallNum::IpcReceiveMessage => match IpcConnectionHandle::from_packed(arg1) {
            Some(connection) => Decoded::Request(Request::Receive { connection }),
            None => Decoded::Reply(ErrorCode::Unknown.to_reg()),
        },
        SyscallNum::IpcAcceptMessage => match IpcBindingHandle::from_packed(arg1) {
            Some(binding) => Decoded::Request(Request::Accept { binding }),
            None => Decoded::Reply(ErrorCode::Unknown.to_reg()),
        },
        SyscallNum::IpcDataWrite => match IpcConnectionHandle::from_packed(arg1) {
            Some(connection) => Decoded::Request(Request::WriteData { connection, src_ptr: UserAddr(arg2), len: arg3 }),
            None => Decoded::Reply(ErrorCode::IpcSendConnectionNotFound.to_reg()),
        },
        SyscallNum::IpcDataRead => match IpcDataHandle::from_packed(arg1) {
            Some(token) => Decoded::Request(Request::ReadData { token, dst_ptr: UserAddr(arg2), len: arg3 }),
            None => Decoded::Reply(ErrorCode::IpcDataNotFound.to_reg()),
        },
        SyscallNum::IpcDataRelease => match IpcDataHandle::from_packed(arg1) {
            Some(token) => Decoded::Request(Request::ReleaseData { token }),
            None => Decoded::Reply(ErrorCode::IpcDataNotFound.to_reg()),
        },
        SyscallNum::IpcListClasses => Decoded::Request(Request::ListClasses {
            buf_ptr: UserAddr(arg1),
            buf_len: arg2,
        }),
        SyscallNum::IpcListServices => Decoded::Request(Request::ListServices {
            class_ptr: UserAddr(arg1),
            buf_ptr: UserAddr(arg2),
            buf_len: arg3,
        }),
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: IpcHost>(host: &H, user: &impl UserMemory, request: Request) -> usize {
    match request {
        Request::Connect { name_ptr } => {
            let Some(service): Option<&str> = user.take_boxed(name_ptr) else {
                return ErrorCode::IpcServerNotFound.to_reg();
            };
            match host.connect(service) {
                Ok(handle) => handle.pack(),
                Err(error) => error.to_reg(),
            }
        }
        Request::Disconnect { connection } => {
            host.disconnect(connection);
            0
        }
        Request::Bind { name_ptr } => {
            let Some(service): Option<&str> = user.take_boxed(name_ptr) else {
                return ErrorCode::IpcServerNotFound.to_reg();
            };
            match host.bind(service) {
                Ok(handle) => handle.pack(),
                Err(error) => error.to_reg(),
            }
        }
        Request::SendMessage { envelope_ptr } => match user.read_message(envelope_ptr) {
            Ok(message) => match host.send_message(&message) {
                Ok(()) => 0,
                Err(error) => error.to_reg(),
            },
            Err(error) => error.to_reg(),
        },
        Request::Receive { connection } => match host.receive(connection) {
            Some(handle) => handle.pack(),
            None => ErrorCode::FutureCapacityExhausted.to_reg(),
        },
        Request::Accept { binding } => match host.accept(binding) {
            Some(handle) => handle.pack(),
            None => ErrorCode::FutureCapacityExhausted.to_reg(),
        },
        Request::WriteData { connection, src_ptr, len } => {
            if len > MAX_DATA_BYTES {
                return ErrorCode::IpcDataTooLarge.to_reg();
            }
            let mut payload = vec![0u8; len];
            if let Err(error) = user.copy_in(src_ptr, &mut payload) {
                return error.to_reg();
            }
            match host.write_data(connection, &payload) {
                Ok(handle) => handle.pack(),
                Err(error) => error.to_reg(),
            }
        }
        Request::ReadData { token, dst_ptr, len } => {
            let mut buffer = vec![0u8; core::cmp::min(len, MAX_DATA_BYTES)];
            match host.read_data(token, &mut buffer) {
                Ok(count) => match user.copy_out(dst_ptr, &buffer[..count]) {
                    Ok(()) => count,
                    Err(error) => error.to_reg(),
                },
                Err(error) => error.to_reg(),
            }
        }
        Request::ReleaseData { token } => match host.release_data(token) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
        Request::ListClasses { buf_ptr, buf_len } => {
            if buf_len > MAX_DATA_BYTES {
                return ErrorCode::IpcDataTooLarge.to_reg();
            }
            let mut buffer = vec![0u8; buf_len];
            let needed = host.list_classes(&mut buffer);
            match user.copy_out(buf_ptr, &buffer) {
                Ok(()) => needed,
                Err(error) => error.to_reg(),
            }
        }
        Request::ListServices {
            class_ptr,
            buf_ptr,
            buf_len,
        } => {
            let Some(class): Option<&str> = user.take_boxed(class_ptr) else {
                return ErrorCode::IpcInvalidName.to_reg();
            };
            if buf_len > MAX_DATA_BYTES {
                return ErrorCode::IpcDataTooLarge.to_reg();
            }
            let mut buffer = vec![0u8; buf_len];
            let needed = host.list_services(class, &mut buffer);
            match user.copy_out(buf_ptr, &buffer) {
                Ok(()) => needed,
                Err(error) => error.to_reg(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syscall::user_memory::tests::FakeUserMemory;
    use core::cell::RefCell;
    use std::format;
    use std::string::{String, ToString};
    use std::vec::Vec;
    use system::ipc::MESSAGE_PAYLOAD_BYTES;

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        envelopes: RefCell<Vec<Message>>,
        payloads: RefCell<Vec<Vec<u8>>>,
        connections: RefCell<Vec<Result<IpcConnectionHandle, ErrorCode>>>,
        bindings: RefCell<Vec<Result<IpcBindingHandle, ErrorCode>>>,
        tokens: RefCell<Vec<Result<IpcDataHandle, ErrorCode>>>,
        statuses: RefCell<Vec<Result<(), ErrorCode>>>,
        futures: RefCell<Vec<Option<FutureHandle>>>,
        read_fills: RefCell<Vec<(Vec<u8>, usize)>>,
        class_writes: RefCell<Vec<(Vec<u8>, usize)>>,
        service_writes: RefCell<Vec<(Vec<u8>, usize)>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                envelopes: RefCell::new(Vec::new()),
                payloads: RefCell::new(Vec::new()),
                connections: RefCell::new(Vec::new()),
                bindings: RefCell::new(Vec::new()),
                tokens: RefCell::new(Vec::new()),
                statuses: RefCell::new(Vec::new()),
                futures: RefCell::new(Vec::new()),
                read_fills: RefCell::new(Vec::new()),
                class_writes: RefCell::new(Vec::new()),
                service_writes: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }
    }

    impl IpcHost for FakeHost {
        fn connect(&self, service: &str) -> Result<IpcConnectionHandle, ErrorCode> {
            self.record(format!("connect {service}"));
            self.connections.borrow_mut().remove(0)
        }

        fn disconnect(&self, connection: IpcConnectionHandle) {
            self.record(format!("disconnect {}", connection.pack()));
        }

        fn bind(&self, service: &str) -> Result<IpcBindingHandle, ErrorCode> {
            self.record(format!("bind {service}"));
            self.bindings.borrow_mut().remove(0)
        }

        fn send_message(&self, envelope: &Message) -> Result<(), ErrorCode> {
            self.record(format!("send_message {}", envelope.conn()));
            self.envelopes.borrow_mut().push(*envelope);
            self.statuses.borrow_mut().remove(0)
        }

        fn receive(&self, connection: IpcConnectionHandle) -> Option<FutureHandle> {
            self.record(format!("receive {}", connection.pack()));
            self.futures.borrow_mut().remove(0)
        }

        fn accept(&self, binding: IpcBindingHandle) -> Option<FutureHandle> {
            self.record(format!("accept {}", binding.pack()));
            self.futures.borrow_mut().remove(0)
        }

        fn write_data(&self, connection: IpcConnectionHandle, payload: &[u8]) -> Result<IpcDataHandle, ErrorCode> {
            self.record(format!("write_data {}", connection.pack()));
            self.payloads.borrow_mut().push(payload.to_vec());
            self.tokens.borrow_mut().remove(0)
        }

        fn read_data(&self, token: IpcDataHandle, destination: &mut [u8]) -> Result<usize, ErrorCode> {
            self.record(format!("read_data {}", token.pack()));
            let (fill, copied) = self.read_fills.borrow_mut().remove(0);
            if copied == 0 {
                return Err(ErrorCode::IpcDataNotReadable);
            }
            destination[..copied].copy_from_slice(&fill[..copied]);
            Ok(copied)
        }

        fn release_data(&self, token: IpcDataHandle) -> Result<(), ErrorCode> {
            self.record(format!("release_data {}", token.pack()));
            self.statuses.borrow_mut().remove(0)
        }

        fn list_classes(&self, buffer: &mut [u8]) -> usize {
            self.record("list_classes".to_string());
            let (fill, needed) = self.class_writes.borrow_mut().remove(0);
            let copied = fill.len().min(buffer.len());
            buffer[..copied].copy_from_slice(&fill[..copied]);
            needed
        }

        fn list_services(&self, class: &str, buffer: &mut [u8]) -> usize {
            self.record(format!("list_services {class}"));
            let (fill, needed) = self.service_writes.borrow_mut().remove(0);
            let copied = fill.len().min(buffer.len());
            buffer[..copied].copy_from_slice(&fill[..copied]);
            needed
        }
    }

    const NOT_A_TOKEN: usize = system::error::ERROR_BIT | 1;
    const SHAPED_BUT_ABSENT: usize = 0x7FFF_FFFF;

    #[test]
    fn decode_answers_the_handle_errors_without_requests() {
        assert!(matches!(decode(SyscallNum::IpcDisconnect, NOT_A_TOKEN, 0, 0), Decoded::Reply(0)));
        assert!(matches!(
            decode(SyscallNum::IpcReceiveMessage, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::Unknown.to_reg()
        ));
        assert!(matches!(
            decode(SyscallNum::IpcAcceptMessage, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::Unknown.to_reg()
        ));
        assert!(matches!(
            decode(SyscallNum::IpcDataWrite, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::IpcSendConnectionNotFound.to_reg()
        ));
        assert!(matches!(
            decode(SyscallNum::IpcDataRead, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::IpcDataNotFound.to_reg()
        ));
        assert!(matches!(
            decode(SyscallNum::IpcDataRelease, NOT_A_TOKEN, 0, 0),
            Decoded::Reply(value) if value == ErrorCode::IpcDataNotFound.to_reg()
        ));
    }

    #[test]
    fn decode_turns_valid_handles_into_domain_requests() {
        assert!(matches!(decode(SyscallNum::IpcConnect, 0x900, 0, 0), Decoded::Request(Request::Connect { name_ptr: UserAddr(0x900) })));
        assert!(matches!(
            decode(SyscallNum::IpcDisconnect, SHAPED_BUT_ABSENT, 0, 0),
            Decoded::Request(Request::Disconnect { .. })
        ));
        assert!(matches!(decode(SyscallNum::IpcBind, 0x900, 0, 0), Decoded::Request(Request::Bind { name_ptr: UserAddr(0x900) })));
        assert!(matches!(
            decode(SyscallNum::IpcDataWrite, SHAPED_BUT_ABSENT, 0x800, 32),
            Decoded::Request(Request::WriteData { src_ptr: UserAddr(0x800), len: 32, .. })
        ));
    }

    #[test]
    fn connect_and_bind_take_the_name_before_the_manager_answers() {
        let cell: &str = "vfs";
        let fake = FakeUserMemory::new();
        let name = fake.alloc(core::mem::size_of::<&str>());
        fake.store(name, cell);
        let host = FakeHost::new();
        host.connections.borrow_mut().push(Ok(IpcConnectionHandle::new(4, 1)));
        let value = handle(&host, &fake, Request::Connect { name_ptr: UserAddr(name) });
        assert_eq!(value, IpcConnectionHandle::new(4, 1).pack());
        assert_eq!(host.calls(), vec!["connect vfs".to_string()]);
        assert_eq!(fake.take_boxed_count(), 1);

        let fake = FakeUserMemory::new();
        let name = fake.alloc(core::mem::size_of::<&str>());
        fake.store(name, cell);
        let host = FakeHost::new();
        host.bindings.borrow_mut().push(Err(ErrorCode::IpcServerNotFound));
        let value = handle(&host, &fake, Request::Bind { name_ptr: UserAddr(name) });
        assert_eq!(value, ErrorCode::IpcServerNotFound.to_reg());
        assert_eq!(host.calls(), vec!["bind vfs".to_string()]);
    }

    #[test]
    fn the_exact_name_bytes_reach_connect_and_bind() {
        let cell: &str = "sérvicé";
        let fake = FakeUserMemory::new();
        let name = fake.alloc(core::mem::size_of::<&str>());
        fake.store(name, cell);
        let host = FakeHost::new();
        host.connections.borrow_mut().push(Ok(IpcConnectionHandle::new(9, 2)));
        let value = handle(&host, &fake, Request::Connect { name_ptr: UserAddr(name) });
        assert_eq!(value, IpcConnectionHandle::new(9, 2).pack());
        assert_eq!(host.calls(), vec![format!("connect {cell}")], "every UTF-8 byte of the name reaches the host unchanged");

        let fake = FakeUserMemory::new();
        let name = fake.alloc(core::mem::size_of::<&str>());
        fake.store(name, cell);
        let host = FakeHost::new();
        host.bindings.borrow_mut().push(Ok(IpcBindingHandle::new(6, 3)));
        let value = handle(&host, &fake, Request::Bind { name_ptr: UserAddr(name) });
        assert_eq!(value, IpcBindingHandle::new(6, 3).pack());
        assert_eq!(host.calls(), vec![format!("bind {cell}")], "every UTF-8 byte of the name reaches the host unchanged");
    }

    #[test]
    fn a_zero_cell_is_reported_by_the_adapter_and_never_reaches_the_host() {
        let fake = FakeUserMemory::new();
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Connect { name_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::IpcServerNotFound.to_reg());
        assert!(host.calls().is_empty(), "a zero cell never reaches host.connect");
        assert_eq!(fake.take_boxed_count(), 1, "the zero cell reaches the reporting adapter");

        let fake = FakeUserMemory::new();
        let host = FakeHost::new();
        let value = handle(&host, &fake, Request::Bind { name_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::IpcServerNotFound.to_reg(), "Bind must not register the empty name");
        assert!(host.calls().is_empty(), "a zero cell never reaches host.bind");
        assert_eq!(fake.take_boxed_count(), 1, "the zero cell reaches the reporting adapter");
    }

    #[test]
    fn send_message_forwards_a_copy_of_the_envelope_to_the_manager() {
        let message = Message::new(7, &[0x5A; MESSAGE_PAYLOAD_BYTES]);
        let fake = FakeUserMemory::new();
        let base = fake.alloc(core::mem::size_of::<Message>());
        fake.write_message(UserAddr(base), &message).unwrap();

        let host = FakeHost::new();
        host.statuses.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &fake, Request::SendMessage { envelope_ptr: UserAddr(base) }), 0);
        assert_eq!(host.envelopes.borrow().as_slice(), &[message]);

        let host = FakeHost::new();
        host.statuses.borrow_mut().push(Err(ErrorCode::IpcSendConnectionCongested));
        assert_eq!(
            handle(&host, &fake, Request::SendMessage { envelope_ptr: UserAddr(base) }),
            ErrorCode::IpcSendConnectionCongested.to_reg()
        );
    }

    #[test]
    fn receive_and_accept_pack_or_report_capacity() {
        let host = FakeHost::new();
        let future = FutureHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        host.futures.borrow_mut().push(Some(future));
        let connection = IpcConnectionHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Receive { connection }), future.pack());

        let host = FakeHost::new();
        host.futures.borrow_mut().push(None);
        let binding = IpcBindingHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::Accept { binding }),
            ErrorCode::FutureCapacityExhausted.to_reg()
        );
    }

    #[test]
    fn data_write_forwards_the_payload_and_packs_the_token() {
        let fake = FakeUserMemory::new();
        let src = fake.alloc(8);
        fake.put_bytes(src, b"payload");
        let host = FakeHost::new();
        host.tokens.borrow_mut().push(Ok(IpcDataHandle::new(3, 1)));
        let connection = IpcConnectionHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        let value = handle(&host, &fake, Request::WriteData { connection, src_ptr: UserAddr(src), len: 7 });
        assert_eq!(value, IpcDataHandle::new(3, 1).pack());
        assert_eq!(host.payloads.borrow().as_slice(), &[b"payload".to_vec()]);
    }

    #[test]
    fn write_data_forwards_a_zero_length_payload() {
        let fake = FakeUserMemory::new();
        let src = fake.alloc(8);
        let host = FakeHost::new();
        host.tokens.borrow_mut().push(Ok(IpcDataHandle::new(5, 1)));
        let connection = IpcConnectionHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        let value = handle(&host, &fake, Request::WriteData { connection, src_ptr: UserAddr(src), len: 0 });
        assert_eq!(value, IpcDataHandle::new(5, 1).pack());
        assert_eq!(host.payloads.borrow().as_slice(), &[Vec::new()]);
    }

    #[test]
    fn data_read_writes_through_the_host_and_answers_the_byte_count() {
        let host = FakeHost::new();
        host.read_fills.borrow_mut().push((b"abc".to_vec(), 3));
        let fake = FakeUserMemory::new();
        let dst = fake.alloc(4);
        let token = IpcDataHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        let value = handle(&host, &fake, Request::ReadData { token, dst_ptr: UserAddr(dst), len: 4 });
        assert_eq!(value, 3);
        assert_eq!(fake.bytes_at(dst, 4), b"abc\0");
    }

    #[test]
    fn read_data_answers_a_host_error_and_leaves_the_destination_untouched() {
        let host = FakeHost::new();
        host.read_fills.borrow_mut().push((Vec::new(), 0));
        let fake = FakeUserMemory::new();
        let dst = fake.alloc(4);
        fake.put_bytes(dst, b"keep");
        let token = IpcDataHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        let value = handle(&host, &fake, Request::ReadData { token, dst_ptr: UserAddr(dst), len: 4 });
        assert_eq!(value, ErrorCode::IpcDataNotReadable.to_reg());
        assert_eq!(fake.bytes_at(dst, 4), b"keep");
    }

    #[test]
    fn disconnect_and_release_answer_zero_through_the_host() {
        let host = FakeHost::new();
        let connection = IpcConnectionHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Disconnect { connection }), 0);
        assert_eq!(host.calls(), vec![format!("disconnect {}", connection.pack())]);

        let host = FakeHost::new();
        host.statuses.borrow_mut().push(Ok(()));
        let token = IpcDataHandle::from_packed(SHAPED_BUT_ABSENT).unwrap();
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::ReleaseData { token }), 0);
        assert_eq!(host.calls(), vec![format!("release_data {}", token.pack())]);
    }

    #[test]
    fn the_listing_numbers_decode_to_their_requests_without_answering() {
        assert!(matches!(
            decode(SyscallNum::IpcListClasses, 0x800, 64, 0),
            Decoded::Request(Request::ListClasses { buf_ptr: UserAddr(0x800), buf_len: 64 })
        ));
        assert!(matches!(
            decode(SyscallNum::IpcListServices, 0x900, 0x800, 64),
            Decoded::Request(Request::ListServices {
                class_ptr: UserAddr(0x900),
                buf_ptr: UserAddr(0x800),
                buf_len: 64
            })
        ));
    }

    #[test]
    fn list_classes_answers_the_needed_size_and_writes_what_fits() {
        let fake = FakeUserMemory::new();
        let dst = fake.alloc(4);
        let host = FakeHost::new();
        host.class_writes.borrow_mut().push((b"hello-world".to_vec(), 42));
        let value = handle(&host, &fake, Request::ListClasses { buf_ptr: UserAddr(dst), buf_len: 4 });
        assert_eq!(value, 42);
        assert_eq!(fake.bytes_at(dst, 4), b"hell");
        assert_eq!(host.calls(), vec!["list_classes".to_string()]);
    }

    #[test]
    fn list_services_takes_the_class_cell_and_writes_the_buffer() {
        let cell: &str = "ethernet";
        let fake = FakeUserMemory::new();
        let name = fake.alloc(core::mem::size_of::<&str>());
        fake.store(name, cell);
        let dst = fake.alloc(8);
        let host = FakeHost::new();
        host.service_writes.borrow_mut().push((vec![7u8; 8], 8));
        let value = handle(
            &host,
            &fake,
            Request::ListServices {
                class_ptr: UserAddr(name),
                buf_ptr: UserAddr(dst),
                buf_len: 8,
            },
        );
        assert_eq!(value, 8);
        assert_eq!(fake.bytes_at(dst, 8), vec![7u8; 8]);
        assert_eq!(host.calls(), vec!["list_services ethernet".to_string()]);
        assert_eq!(fake.take_boxed_count(), 1);
    }

    #[test]
    fn a_zero_class_cell_is_refused_before_the_host_and_the_buffer() {
        let fake = FakeUserMemory::new();
        let host = FakeHost::new();
        let value = handle(
            &host,
            &fake,
            Request::ListServices {
                class_ptr: UserAddr(0),
                buf_ptr: UserAddr(0),
                buf_len: 0,
            },
        );
        assert_eq!(value, ErrorCode::IpcInvalidName.to_reg());
        assert!(host.calls().is_empty(), "a zero class cell never reaches host.list_services");
        assert_eq!(fake.take_boxed_count(), 1, "the zero cell reaches the reporting adapter");
    }
}
