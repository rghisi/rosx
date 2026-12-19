#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;

const SPEC: Spec = Spec {
    name: "shell",
    summary: "the interactive shell; built-ins: ls clear rose sleep random; takes no arguments",
    usage: &["shell"],
    commands: &[],
    examples: &["shell"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    shell::shell::main();
}
