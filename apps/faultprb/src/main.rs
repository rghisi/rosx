#![no_std]

use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::println;
use usrlib::syscall::Syscall;
use system::syscall_numbers::SyscallNum;

const KERNEL_TEXT: u64 = 0xFFFF_8000_0010_0000;
const KERNEL_RODATA: u64 = 0xFFFF_8000_0015_0000;

const SPEC: Spec = Spec {
    name: "faultprb",
    summary: "probe CPU faults on the x86_64-mmu port",
    usage: &["faultprb <null|text|high|rodata|overflow|thread|syscall>"],
    commands: &[
        Command {
            name: "null",
            usage: "",
            summary: "write to address 0",
        },
        Command {
            name: "text",
            usage: "",
            summary: "write to the start of kernel text",
        },
        Command {
            name: "high",
            usage: "",
            summary: "write to 4 GiB",
        },
        Command {
            name: "rodata",
            usage: "",
            summary: "write to the start of kernel read-only data",
        },
        Command {
            name: "overflow",
            usage: "",
            summary: "recurse into the task stack guard page",
        },
        Command {
            name: "thread",
            usage: "",
            summary: "fault in a second thread of the same program",
        },
        Command {
            name: "syscall",
            usage: "",
            summary: "pass kernel text as a syscall output pointer",
        },
    ],
    examples: &[
        "faultprb null",
        "faultprb text",
        "faultprb high",
        "faultprb rodata",
        "faultprb overflow",
        "faultprb thread",
        "faultprb syscall",
    ],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let requested: &[&str] = if arguments.len() > 1 {
        &arguments[1..]
    } else {
        &[]
    };
    match requested {
        ["null"] => {
            write_probe(0, false);
            println!("faultprb null: write returned");
        }
        ["text"] => {
            write_probe(KERNEL_TEXT, true);
            println!("faultprb text: write returned");
        }
        ["high"] => {
            write_probe(0x1_0000_0000, false);
            println!("faultprb high: write returned");
        }
        ["rodata"] => {
            write_probe(KERNEL_RODATA, true);
            println!("faultprb rodata: write returned");
        }
        ["overflow"] => {
            let _ = overflow_probe();
        }
        ["thread"] => thread_probe(),
        ["syscall"] => syscall_probe(),
        [] => println!("{}", help::render(&SPEC, help::Topic::Overview)),
        _ => println!("{}", help::usage_error(&SPEC)),
    }
}

/// Deliberately volatile: M0 proves the accesses return on the unprotected
/// twin; later page permissions must turn them into CPU faults.
/// See docs/rationale/fault-probe-volatile-access.md.
fn write_probe(address: u64, preserve: bool) {
    unsafe {
        let pointer = address as *mut u8;
        let value = if preserve { pointer.read_volatile() } else { 0 };
        pointer.write_volatile(value);
    }
}

fn thread_probe() {
    println!("faultprb thread: spawning worker");
    let Some(worker) = Syscall::spawn(thread_fault as *const () as usize) else {
        println!("faultprb thread: spawn failed");
        return;
    };
    let _ = Syscall::wait_for_exit_status(worker);
    println!("faultprb thread: main returned");
}

fn thread_fault() {
    write_probe(0, false);
    println!("faultprb thread: worker write returned");
}

fn syscall_probe() {
    let Some(worker) = Syscall::spawn(noop as *const () as usize) else {
        println!("faultprb syscall: spawn failed");
        return;
    };
    while !Syscall::is_future_completed(worker) {
        Syscall::task_yield();
    }
    usrlib::arch::raw_syscall(
        SyscallNum::WaitFuture as usize,
        worker.value(),
        KERNEL_TEXT as usize,
        0,
        0,
    );
    println!("faultprb syscall: output write returned");
}

fn noop() {}

#[inline(never)]
fn overflow_probe() -> usize {
    println!("faultprb overflow: function={:#x}", overflow_frame as *const () as usize);
    let result = overflow_frame(usize::MAX);
    println!("faultprb overflow: recursion returned");
    result
}

/// Keeps a volatile stack frame alive during deliberate recursion.
/// See docs/rationale/fault-probe-volatile-access.md.
#[inline(never)]
fn overflow_frame(depth: usize) -> usize {
    let mut frame = [0u8; 1024];
    let value = unsafe {
        for byte in &mut frame {
            core::ptr::write_volatile(byte, depth as u8);
        }
        core::ptr::read_volatile(frame.as_ptr()) as usize
    };
    if depth == 0 {
        return value;
    }
    let recurse = core::hint::black_box(overflow_frame as fn(usize) -> usize);
    recurse(depth - 1) + value
}
