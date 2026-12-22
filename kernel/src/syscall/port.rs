use crate::platform::portio::PortWidth;
use super::user_memory::{UserAddr, UserMemory};
use alloc::vec;
use system::error::ErrorCode;
use system::syscall_numbers::SyscallNum;

use super::Decoded;
pub(crate) trait PortHost {
    fn authorize_single(&self, raw_port: usize, raw_width: usize) -> Result<(u16, PortWidth), ErrorCode>;

    fn authorize_block(&self, raw_port: usize, raw_count: usize) -> Result<(u16, usize), ErrorCode>;

    fn acquire(&self, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode>;

    fn release(&self, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode>;

    fn read(&self, port: u16, width: PortWidth) -> u32;

    fn write(&self, port: u16, value: u32, width: PortWidth);

    fn read_words(&self, port: u16, destination: &mut [u16]);

    fn write_words(&self, port: u16, source: &[u16]);

    fn irq_subscribe(&self, raw_irq: usize) -> Result<(), ErrorCode>;

    fn irq_clear(&self, raw_irq: usize) -> Result<(), ErrorCode>;
}

pub(crate) enum Request {
    In {
        raw_port: usize,
        raw_width: usize,
        out_ptr: UserAddr,
    },
    Out {
        raw_port: usize,
        value: usize,
        raw_width: usize,
    },
    InBlock {
        raw_port: usize,
        dst_ptr: UserAddr,
        raw_count: usize,
    },
    OutBlock {
        raw_port: usize,
        src_ptr: UserAddr,
        raw_count: usize,
    },
    Acquire {
        raw_base: usize,
        raw_end: usize,
    },
    Release {
        raw_base: usize,
        raw_end: usize,
    },
    Subscribe {
        raw_irq: usize,
    },
    Clear {
        raw_irq: usize,
    },
}


pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, arg3: usize) -> Decoded<Request> {
    match request {
        SyscallNum::PortIn => Decoded::Request(Request::In { raw_port: arg1, raw_width: arg2, out_ptr: UserAddr(arg3) }),
        SyscallNum::PortOut => Decoded::Request(Request::Out { raw_port: arg1, value: arg2, raw_width: arg3 }),
        SyscallNum::PortInBlock => Decoded::Request(Request::InBlock { raw_port: arg1, dst_ptr: UserAddr(arg2), raw_count: arg3 }),
        SyscallNum::PortOutBlock => Decoded::Request(Request::OutBlock { raw_port: arg1, src_ptr: UserAddr(arg2), raw_count: arg3 }),
        SyscallNum::PortAcquire => Decoded::Request(Request::Acquire { raw_base: arg1, raw_end: arg2 }),
        SyscallNum::PortRelease => Decoded::Request(Request::Release { raw_base: arg1, raw_end: arg2 }),
        SyscallNum::IrqSubscribe => Decoded::Request(Request::Subscribe { raw_irq: arg1 }),
        SyscallNum::IrqClear => Decoded::Request(Request::Clear { raw_irq: arg1 }),
        _ => unreachable!(),
    }
}

pub(crate) fn handle<H: PortHost>(host: &H, user: &impl UserMemory, request: Request) -> usize {
    match request {
        Request::In { raw_port, raw_width, out_ptr } => match host.authorize_single(raw_port, raw_width) {
            Err(error) => error.to_reg(),
            Ok(_) if out_ptr.0 == 0 => ErrorCode::PortRequestInvalid.to_reg(),
            Ok((port, width)) => {
                let value = host.read(port, width);
                match user.write_u32(out_ptr, value) {
                    Ok(()) => 0,
                    Err(error) => error.to_reg(),
                }
            }
        },
        Request::Out { raw_port, value, raw_width } => match host.authorize_single(raw_port, raw_width) {
            Err(error) => error.to_reg(),
            Ok((port, width)) => {
                host.write(port, value as u32, width);
                0
            }
        },
        Request::InBlock { raw_port, dst_ptr, raw_count } => match host.authorize_block(raw_port, raw_count) {
            Err(error) => error.to_reg(),
            Ok((port, count)) => {
                let mut words = vec![0u16; count];
                host.read_words(port, &mut words);
                match user.write_words(dst_ptr, &words) {
                    Ok(()) => 0,
                    Err(error) => error.to_reg(),
                }
            }
        },
        Request::OutBlock { raw_port, src_ptr, raw_count } => match host.authorize_block(raw_port, raw_count) {
            Err(error) => error.to_reg(),
            Ok((port, count)) => {
                let mut words = vec![0u16; count];
                match user.read_words(src_ptr, &mut words) {
                    Ok(()) => {
                        host.write_words(port, &words);
                        0
                    }
                    Err(error) => error.to_reg(),
                }
            }
        },
        Request::Acquire { raw_base, raw_end } => match host.acquire(raw_base, raw_end) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
        Request::Release { raw_base, raw_end } => match host.release(raw_base, raw_end) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
        Request::Subscribe { raw_irq } => match host.irq_subscribe(raw_irq) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
        Request::Clear { raw_irq } => match host.irq_clear(raw_irq) {
            Ok(()) => 0,
            Err(error) => error.to_reg(),
        },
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

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        single_grants: RefCell<Vec<Result<(u16, PortWidth), ErrorCode>>>,
        block_grants: RefCell<Vec<Result<(u16, usize), ErrorCode>>>,
        pool_grants: RefCell<Vec<Result<(), ErrorCode>>>,
        irqs: RefCell<Vec<Result<(), ErrorCode>>>,
        reads: RefCell<Vec<u32>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                single_grants: RefCell::new(Vec::new()),
                block_grants: RefCell::new(Vec::new()),
                pool_grants: RefCell::new(Vec::new()),
                irqs: RefCell::new(Vec::new()),
                reads: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }
    }

    impl PortHost for FakeHost {
        fn authorize_single(&self, raw_port: usize, raw_width: usize) -> Result<(u16, PortWidth), ErrorCode> {
            self.record(format!("authorize_single {raw_port} {raw_width}"));
            self.single_grants.borrow_mut().remove(0)
        }

        fn authorize_block(&self, raw_port: usize, raw_count: usize) -> Result<(u16, usize), ErrorCode> {
            self.record(format!("authorize_block {raw_port} {raw_count}"));
            self.block_grants.borrow_mut().remove(0)
        }

        fn acquire(&self, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode> {
            self.record(format!("acquire {raw_base} {raw_end}"));
            self.pool_grants.borrow_mut().remove(0)
        }

        fn release(&self, raw_base: usize, raw_end: usize) -> Result<(), ErrorCode> {
            self.record(format!("release {raw_base} {raw_end}"));
            self.pool_grants.borrow_mut().remove(0)
        }

        fn read(&self, port: u16, width: PortWidth) -> u32 {
            self.record(format!("read {} {}", port, width as u32));
            self.reads.borrow_mut().remove(0)
        }

        fn write(&self, port: u16, value: u32, width: PortWidth) {
            self.record(format!("write {} {} {}", port, value, width as u32));
        }

        fn read_words(&self, port: u16, destination: &mut [u16]) {
            self.record(format!("read_words {port}"));
            for word in destination.iter_mut() {
                *word = 0xBEEF;
            }
        }

        fn write_words(&self, port: u16, source: &[u16]) {
            self.record(format!("write_words {port} {:?}", source));
        }

        fn irq_subscribe(&self, raw_irq: usize) -> Result<(), ErrorCode> {
            self.record(format!("irq_subscribe {raw_irq}"));
            self.irqs.borrow_mut().remove(0)
        }

        fn irq_clear(&self, raw_irq: usize) -> Result<(), ErrorCode> {
            self.record(format!("irq_clear {raw_irq}"));
            self.irqs.borrow_mut().remove(0)
        }
    }

    #[test]
    fn decode_turns_every_port_call_into_a_request() {
        assert!(matches!(
            decode(SyscallNum::PortIn, 0x3F8, 1, 0x900),
            Decoded::Request(Request::In { raw_port: 0x3F8, raw_width: 1, out_ptr: UserAddr(0x900) })
        ));
        assert!(matches!(
            decode(SyscallNum::PortOut, 0x3F8, 0x55, 2),
            Decoded::Request(Request::Out { raw_port: 0x3F8, value: 0x55, raw_width: 2 })
        ));
        assert!(matches!(
            decode(SyscallNum::PortInBlock, 0x60, 0x900, 4),
            Decoded::Request(Request::InBlock { raw_port: 0x60, dst_ptr: UserAddr(0x900), raw_count: 4 })
        ));
        assert!(matches!(
            decode(SyscallNum::PortOutBlock, 0x60, 0x900, 4),
            Decoded::Request(Request::OutBlock { raw_port: 0x60, src_ptr: UserAddr(0x900), raw_count: 4 })
        ));
        assert!(matches!(decode(SyscallNum::PortAcquire, 0x10, 0x20, 0), Decoded::Request(Request::Acquire { raw_base: 0x10, raw_end: 0x20 })));
        assert!(matches!(decode(SyscallNum::PortRelease, 0x10, 0x20, 0), Decoded::Request(Request::Release { raw_base: 0x10, raw_end: 0x20 })));
    }

    #[test]
    fn port_in_asks_authorization_before_the_out_pointer() {
        let host = FakeHost::new();
        host.single_grants.borrow_mut().push(Err(ErrorCode::PortAccessDenied));
        let value = handle(&host, &FakeUserMemory::new(), Request::In { raw_port: 0x3F8, raw_width: 1, out_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::PortAccessDenied.to_reg());
        assert_eq!(host.calls(), vec!["authorize_single 1016 1".to_string()]);
    }

    #[test]
    fn port_in_with_a_null_out_pointer_reads_nothing() {
        let host = FakeHost::new();
        host.single_grants.borrow_mut().push(Ok((0x3F8, PortWidth::Byte)));
        let value = handle(&host, &FakeUserMemory::new(), Request::In { raw_port: 0x3F8, raw_width: 1, out_ptr: UserAddr(0) });
        assert_eq!(value, ErrorCode::PortRequestInvalid.to_reg());
        assert_eq!(host.calls(), vec!["authorize_single 1016 1".to_string()]);
    }

    #[test]
    fn port_in_reads_then_writes_and_port_out_writes_after_authorization() {
        let host = FakeHost::new();
        host.single_grants.borrow_mut().push(Ok((0x3F8, PortWidth::Byte)));
        host.reads.borrow_mut().push(0x5A);
        let fake = FakeUserMemory::new();
        let at = fake.alloc(4);
        let value = handle(&host, &fake, Request::In { raw_port: 0x3F8, raw_width: 1, out_ptr: UserAddr(at) });
        assert_eq!(value, 0);
        assert_eq!(fake.writes(), vec![(at, 0x5Au32.to_le_bytes().to_vec())]);

        let host = FakeHost::new();
        host.single_grants.borrow_mut().push(Ok((0x3F8, PortWidth::Word)));
        let value = handle(&host, &FakeUserMemory::new(), Request::Out { raw_port: 0x3F8, value: 0x55, raw_width: 2 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["authorize_single 1016 2".to_string(), "write 1016 85 2".to_string()]);
    }

    #[test]
    fn port_blocks_move_words_between_user_memory_and_the_host() {
        let host = FakeHost::new();
        host.block_grants.borrow_mut().push(Ok((0x60, 2)));
        let fake = FakeUserMemory::new();
        let dst = fake.alloc(4);
        let value = handle(&host, &fake, Request::InBlock { raw_port: 0x60, dst_ptr: UserAddr(dst), raw_count: 2 });
        assert_eq!(value, 0);
        let mut words = [0u16; 2];
        fake.read_words(UserAddr(dst), &mut words).unwrap();
        assert_eq!(words, [0xBEEF, 0xBEEF]);

        let host = FakeHost::new();
        host.block_grants.borrow_mut().push(Ok((0x60, 2)));
        let fake = FakeUserMemory::new();
        let src = fake.alloc(4);
        fake.put_words(src, &[0x11, 0x22]);
        let value = handle(&host, &fake, Request::OutBlock { raw_port: 0x60, src_ptr: UserAddr(src), raw_count: 2 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["authorize_block 96 2".to_string(), "write_words 96 [17, 34]".to_string()]);
    }

    #[test]
    fn port_blocks_with_a_zero_count_authorize_and_move_no_words() {
        let host = FakeHost::new();
        host.block_grants.borrow_mut().push(Ok((0x60, 0)));
        let fake = FakeUserMemory::new();
        let dst = fake.alloc(4);
        let value = handle(&host, &fake, Request::InBlock { raw_port: 0x60, dst_ptr: UserAddr(dst), raw_count: 0 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["authorize_block 96 0".to_string(), "read_words 96".to_string()]);
        assert_eq!(fake.bytes_at(dst, 4), [0, 0, 0, 0]);

        let host = FakeHost::new();
        host.block_grants.borrow_mut().push(Ok((0x60, 0)));
        let fake = FakeUserMemory::new();
        let src = fake.alloc(4);
        let value = handle(&host, &fake, Request::OutBlock { raw_port: 0x60, src_ptr: UserAddr(src), raw_count: 0 });
        assert_eq!(value, 0);
        assert_eq!(host.calls(), vec!["authorize_block 96 0".to_string(), "write_words 96 []".to_string()]);
    }

    #[test]
    fn port_blocks_answer_the_authorization_error_without_io() {
        let host = FakeHost::new();
        host.block_grants.borrow_mut().push(Err(ErrorCode::PortAccessDenied));
        let fake = FakeUserMemory::new();
        let dst = fake.alloc(4);
        let value = handle(&host, &fake, Request::InBlock { raw_port: 0x60, dst_ptr: UserAddr(dst), raw_count: 2 });
        assert_eq!(value, ErrorCode::PortAccessDenied.to_reg());
        assert_eq!(host.calls(), vec!["authorize_block 96 2".to_string()]);
        assert_eq!(fake.bytes_at(dst, 4), [0, 0, 0, 0]);
    }

    #[test]
    fn acquire_and_release_answer_zero_or_the_grant_error() {
        let host = FakeHost::new();
        host.pool_grants.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Acquire { raw_base: 0x10, raw_end: 0x20 }), 0);

        let host = FakeHost::new();
        host.pool_grants.borrow_mut().push(Err(ErrorCode::PortAccessDenied));
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::Release { raw_base: 0x10, raw_end: 0x20 }),
            ErrorCode::PortAccessDenied.to_reg()
        );
    }

    #[test]
    fn irq_calls_decode_and_map_the_controller_error() {
        assert!(matches!(decode(SyscallNum::IrqSubscribe, 0x24, 0, 0), Decoded::Request(Request::Subscribe { raw_irq: 0x24 })));
        assert!(matches!(decode(SyscallNum::IrqClear, 0x24, 0, 0), Decoded::Request(Request::Clear { raw_irq: 0x24 })));

        let host = FakeHost::new();
        host.irqs.borrow_mut().push(Ok(()));
        assert_eq!(handle(&host, &FakeUserMemory::new(), Request::Subscribe { raw_irq: 0x24 }), 0);

        let host = FakeHost::new();
        host.irqs.borrow_mut().push(Err(ErrorCode::IrqControllerUnavailable));
        assert_eq!(
            handle(&host, &FakeUserMemory::new(), Request::Clear { raw_irq: 0x24 }),
            ErrorCode::IrqControllerUnavailable.to_reg()
        );
    }
}
