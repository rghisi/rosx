#![no_std]

extern crate alloc;

use alloc::string::String;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::{print, println};
use usrlib::syscall::Syscall;

const TICK_MS: u64 = 100;
const ANNOUNCE_EVERY_TICKS: u32 = 10;

const SPEC: Spec = Spec {
    name: "spinner",
    summary: "print a tick every second; a background-load toy",
    usage: &["spinner"],
    commands: &[],
    examples: &["spinner &"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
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
