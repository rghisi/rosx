#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "mkdir",
    summary: "create a directory on the mounted filesystem",
    usage: &["mkdir <path>"],
    commands: &[],
    examples: &["mkdir docs"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let requested: &[&str] = if arguments.is_empty() {
        &[]
    } else {
        &arguments[1..]
    };
    if requested.is_empty() {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    }
    let [path] = requested else {
        println!("{}", help::usage_error(&SPEC));
        return;
    };
    let Ok(vfs) = Vfs::connect() else {
        println!("mkdir no filesystem service");
        return;
    };
    match vfs.mkdir(path) {
        Ok(()) => println!("mkdir ok {path}"),
        Err(error) => println!("mkdir failed: {error:?}"),
    }
    vfs.disconnect();
}
