#![no_std]

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use usrlib::syscall::Syscall;

const SPEC: Spec = Spec {
    name: "exiter",
    summary: "exit with a code or panic, for the exit-status tests",
    usage: &["exiter [code|panic]"],
    commands: &[],
    examples: &["exiter 7", "exiter panic"],
};

fn main() {
    if let Some(topic) = help::wants_help(&usrlib::args()) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    match usrlib::args().get(1).copied() {
        None => {}
        Some("panic") => panic!("exiter was told to panic"),
        Some(argument) => match argument.parse::<u32>() {
            Ok(code) => Syscall::exit(code),
            Err(_) => {
                println!("{}", help::usage_error(&SPEC));
                Syscall::exit(2);
            }
        },
    }
}
