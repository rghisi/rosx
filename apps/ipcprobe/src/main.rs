#![no_std]

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;

const SPEC: Spec = Spec {
    name: "ipcprobe",
    summary: "probe the IPC lifetime and routing bugs, one case per bug",
    usage: &["ipcprobe <case>"],
    commands: &[],
    examples: &["ipcprobe help"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    println!("{}", help::usage_error(&SPEC));
}
