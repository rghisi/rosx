use core::alloc::Layout;
use system::syscall_numbers::SyscallNum;

pub(crate) trait MemoryHost {
    fn alloc_for_caller_group(&self, layout: Layout) -> usize;

    fn dealloc_owned(&self, ptr: usize, layout: Layout);
}

pub(crate) enum Request {
    Alloc {
        layout: Layout,
    },
    Dealloc {
        ptr: usize,
        layout: Layout,
    },
}

pub(crate) enum Decoded {
    Request(Request),
    Reply(usize),
}

pub(crate) fn decode(request: SyscallNum, arg1: usize, arg2: usize, arg3: usize) -> Decoded {
    match request {
        SyscallNum::Alloc => match Layout::from_size_align(arg1, arg2) {
            Ok(layout) => Decoded::Request(Request::Alloc { layout }),
            Err(_) => Decoded::Reply(0),
        },
        SyscallNum::Dealloc => match Layout::from_size_align(arg2, arg3) {
            Ok(layout) => Decoded::Request(Request::Dealloc { ptr: arg1, layout }),
            Err(_) => Decoded::Reply(0),
        },
        _ => Decoded::Reply(0),
    }
}

pub(crate) fn handle<H: MemoryHost>(host: &H, request: Request) -> usize {
    match request {
        Request::Alloc { layout } => host.alloc_for_caller_group(layout),
        Request::Dealloc { ptr, layout } => {
            host.dealloc_owned(ptr, layout);
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use std::format;
    use std::string::String;
    use std::vec::Vec;

    struct FakeHost {
        calls: RefCell<Vec<String>>,
        allocations: RefCell<Vec<usize>>,
    }

    impl FakeHost {
        fn new() -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                allocations: RefCell::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }

        fn record(&self, call: String) {
            self.calls.borrow_mut().push(call);
        }
    }

    impl MemoryHost for FakeHost {
        fn alloc_for_caller_group(&self, layout: Layout) -> usize {
            self.record(format!("alloc {} {}", layout.size(), layout.align()));
            self.allocations.borrow_mut().remove(0)
        }

        fn dealloc_owned(&self, ptr: usize, layout: Layout) {
            self.record(format!("dealloc {} {} {}", ptr, layout.size(), layout.align()));
        }
    }

    fn layout(size: usize, align: usize) -> Layout {
        Layout::from_size_align(size, align).unwrap()
    }

    #[test]
    fn decode_answers_malformed_layouts_without_a_request() {
        assert!(matches!(decode(SyscallNum::Alloc, 64, 3, 0), Decoded::Reply(0)));
        assert!(matches!(decode(SyscallNum::Alloc, 64, 0, 0), Decoded::Reply(0)));
        assert!(matches!(decode(SyscallNum::Dealloc, 0x8000, 64, 3), Decoded::Reply(0)));
    }

    #[test]
    fn decode_turns_valid_layouts_into_domain_requests() {
        assert!(matches!(
            decode(SyscallNum::Alloc, 64, 8, 0),
            Decoded::Request(Request::Alloc { layout }) if layout.size() == 64 && layout.align() == 8
        ));
        assert!(matches!(
            decode(SyscallNum::Dealloc, 0x8000, 64, 8),
            Decoded::Request(Request::Dealloc { ptr, layout }) if ptr == 0x8000 && layout.size() == 64 && layout.align() == 8
        ));
        assert!(matches!(decode(SyscallNum::WaitFuture, 64, 8, 0), Decoded::Reply(0)));
    }

    #[test]
    fn alloc_answers_the_host_pointer() {
        let host = FakeHost::new();
        host.allocations.borrow_mut().push(0xDEAD_0000);
        assert_eq!(handle(&host, Request::Alloc { layout: layout(64, 8) }), 0xDEAD_0000);
        assert_eq!(host.calls(), vec!["alloc 64 8".to_string()]);
    }

    #[test]
    fn alloc_answers_zero_when_the_host_finds_no_group_for_the_caller() {
        let host = FakeHost::new();
        host.allocations.borrow_mut().push(0);
        assert_eq!(handle(&host, Request::Alloc { layout: layout(64, 8) }), 0);
        assert_eq!(host.calls(), vec!["alloc 64 8".to_string()]);
    }

    #[test]
    fn dealloc_hands_the_pointer_and_layout_back_and_answers_zero() {
        let host = FakeHost::new();
        assert_eq!(handle(&host, Request::Dealloc { ptr: 0x8000, layout: layout(64, 8) }), 0);
        assert_eq!(host.calls(), vec!["dealloc 32768 64 8".to_string()]);
    }
}
