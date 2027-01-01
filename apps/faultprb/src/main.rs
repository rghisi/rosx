#![no_std]

use usrlib::help;
use usrlib::help::{Command, Spec};
use usrlib::println;

const KERNEL_TEXT: u64 = 0xFFFF_8000_0010_0000;
const KERNEL_RODATA: u64 = 0xFFFF_8000_0014_2000;

const SPEC: Spec = Spec {
    name: "faultprb",
    summary: "probe CPU faults on the x86_64-mmu port",
    usage: &["faultprb <null|text|high|rodata>"],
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
    ],
    examples: &["faultprb null", "faultprb text", "faultprb high", "faultprb rodata"],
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
