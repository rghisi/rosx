#![no_std]

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use usrlib::syscall::Syscall;

const LEAK_LIMIT: usize = 4096;

const SPEC: Spec = Spec {
    name: "leaky",
    summary: "abandon waitsets until the limit refuses, to probe the reclaim path",
    usage: &["leaky"],
    commands: &[],
    examples: &["leaky"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let mut abandoned = 0usize;
    while abandoned < LEAK_LIMIT {
        match Syscall::waitset_create() {
            Ok(_) => abandoned += 1,
            Err(_) => break,
        }
    }
    println!("LEAKY ABANDONED {} WAITSETS", abandoned);
}
