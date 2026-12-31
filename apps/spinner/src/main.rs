#![no_std]

extern crate alloc;

use alloc::string::String;
use core::hint::black_box;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::{print, println};
use usrlib::syscall::Syscall;

const TICK_MS: u64 = 100;
const ANNOUNCE_EVERY_TICKS: u32 = 10;

const SPEC: Spec = Spec {
    name: "spinner",
    summary: "print a tick every second, or run a silent CPU load",
    usage: &["spinner", "spinner busy"],
    commands: &[help::Command {
        name: "busy",
        usage: "",
        summary: "run without yielding or printing",
    }],
    examples: &["spinner &", "spinner busy &"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    if arguments.get(1).copied() == Some("busy") {
        busy();
    }
    println!("spinner ready");
    let mut ticks: u32 = 0;
    loop {
        Syscall::sleep(TICK_MS);
        ticks += 1;
        if ticks % ANNOUNCE_EVERY_TICKS == 0 {
            let line: String = alloc::format!("spinner tick {}\n", ticks);
            print!("{}", line);
        }
    }
}

fn busy() -> ! {
    let mut state = 0x9E37_79B9u32;
    loop {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        black_box(state);
    }
}
