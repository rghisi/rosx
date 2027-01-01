#![no_std]

use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::println;
use usrlib::syscall::Syscall;
use system::syscall_numbers::SyscallNum;

const KERNEL_TEXT: u64 = 0xFFFF_8000_0010_0000;

const SPEC: Spec = Spec {
    name: "faultprb",
    summary: "probe CPU faults on the x86_64-mmu port",
    usage: &[
        "faultprb <null|text|high|overflow|thread|syscall>",
        "faultprb rodata <hex-address>",
    ],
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
            usage: "<hex-address>",
            summary: "write to a supplied kernel read-only data address",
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
            summary: "pass kernel text as a syscall output pointer and restore it on flat ports",
        },
    ],
    examples: &[
        "faultprb null",
        "faultprb text",
        "faultprb high",
        "faultprb rodata <hex-address>",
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
        ["rodata"] => println!("{}", help::render(&SPEC, help::Topic::Named("rodata"))),
        ["rodata", address] => {
            let Some(address) = parse_hex_address(address) else {
                println!("{}", help::usage_error(&SPEC));
                return;
            };
            write_probe(address, true);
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

#[derive(Clone, Copy)]
enum ProbeAccess {
    Zero,
    Preserve,
    Read,
    Restore([u8; 4]),
}

/// Deliberately volatile: M0 proves the accesses return on the unprotected
/// twin; later page permissions must turn them into CPU faults.
/// See docs/rationale/fault-probe-volatile-access.md.
fn probe_access(address: u64, access: ProbeAccess) -> [u8; 4] {
    unsafe {
        let pointer = address as *mut u8;
        let mut original = [0u8; 4];
        if matches!(access, ProbeAccess::Zero) {
            pointer.write_volatile(0);
            return original;
        }
        for (index, byte) in original.iter_mut().enumerate() {
            *byte = pointer.add(index).read_volatile();
        }
        match access {
            ProbeAccess::Preserve => {
                for (index, byte) in original.iter().enumerate() {
                    pointer.add(index).write_volatile(*byte);
                }
            }
            ProbeAccess::Restore(value) => {
                for (index, byte) in value.iter().enumerate() {
                    pointer.add(index).write_volatile(*byte);
                }
            }
            ProbeAccess::Read | ProbeAccess::Zero => {}
        }
        original
    }
}

fn parse_hex_address(text: &str) -> Option<u64> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.is_empty() || digits.len() > 16 {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}

fn write_probe(address: u64, preserve: bool) {
    let access = if preserve {
        ProbeAccess::Preserve
    } else {
        ProbeAccess::Zero
    };
    let _ = probe_access(address, access);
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
    let original = probe_access(KERNEL_TEXT, ProbeAccess::Read);
    usrlib::arch::raw_syscall(
        SyscallNum::WaitFuture as usize,
        worker.value(),
        KERNEL_TEXT as usize,
        0,
        0,
    );
    let _ = probe_access(KERNEL_TEXT, ProbeAccess::Restore(original));
    println!("faultprb syscall: output write returned; original restored");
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
