use crate::allocator::UsrAllocator;
use crate::arch;
use alloc::vec::Vec;
use core::ffi::CStr;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicI32, AtomicPtr, Ordering};
use system::pipe::{Marker, STDIO_MARKER_BYTE, parse_marker};
use system::syscall_numbers::SyscallNum;

#[global_allocator]
static RUNTIME_ALLOCATOR: UsrAllocator = UsrAllocator;

static ARGUMENT_COUNT: AtomicI32 = AtomicI32::new(0);
static ARGUMENT_VECTORS: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

unsafe extern "C" {
    fn main(argc: isize, argv: *const *const u8) -> isize;
}

/// Program entry: the kernel enters here with argc/argv; the extern
/// `main` above is the rustc-generated `start` lang item body with this
/// app's `main` call injected. The program leaves through the Exit
/// syscall, never by returning into the kernel. See
/// docs/rationale/user-program-entry.md.
#[unsafe(no_mangle)]
pub extern "C" fn _start(argc: isize, argv: *const *const u8) -> ! {
    let code = unsafe { main(argc, argv) };
    crate::syscall::Syscall::exit(code as u32)
}

#[lang = "start"]
fn start<T: 'static>(main: fn() -> T, argc: isize, argv: *const *const u8, _sigpipe: u8) -> isize {
    ARGUMENT_COUNT.store(argc as i32, Ordering::Relaxed);
    ARGUMENT_VECTORS.store(argv as *mut u8, Ordering::Relaxed);
    if let Some(marker) = startup_marker() {
        crate::stdio::init(marker);
    }
    main();
    crate::stdio::detach();
    0
}

pub fn argc() -> i32 {
    ARGUMENT_COUNT.load(Ordering::Relaxed)
}

pub fn argv() -> *const *const u8 {
    ARGUMENT_VECTORS.load(Ordering::Relaxed) as *const *const u8
}

fn for_each_arg(visit: &mut dyn FnMut(&'static str)) {
    let argv = argv();
    if argv.is_null() {
        return;
    }
    for index in 0..argc() {
        if let Ok(text) =
            unsafe { CStr::from_ptr(argv.add(index as usize).read() as *const core::ffi::c_char) }
                .to_str()
        {
            visit(text);
        }
    }
}

pub fn args() -> Vec<&'static str> {
    let mut collected = Vec::new();
    for_each_arg(&mut |text| {
        if !text.starts_with(STDIO_MARKER_BYTE as char) {
            collected.push(text);
        }
    });
    collected
}

fn startup_marker() -> Option<Marker> {
    let mut found = None;
    for_each_arg(&mut |text| {
        if found.is_none() {
            found = parse_marker(text);
        }
    });
    found
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    match info.location() {
        Some(location) => {
            print_raw("panic at ");
            print_raw(location.file());
            print_raw(":");
            print_number(location.line());
        }
        None => print_raw("panic"),
    }
    print_raw("\n");
    crate::stdio::detach();
    crate::syscall::Syscall::exit(system::exit::EXIT_CODE_PANIC)
}

fn print_raw(text: &str) {
    arch::raw_syscall(
        SyscallNum::Print as usize,
        text.as_ptr() as usize,
        text.len(),
        0,
        0,
    );
}

fn print_number(value: u32) {
    let mut buffer = [0u8; 10];
    let mut index = buffer.len();
    let mut remaining = value;
    loop {
        index -= 1;
        buffer[index] = b'0' + (remaining % 10) as u8;
        remaining /= 10;
        if remaining == 0 {
            break;
        }
    }
    print_raw(core::str::from_utf8(&buffer[index..]).unwrap_or(""));
}
