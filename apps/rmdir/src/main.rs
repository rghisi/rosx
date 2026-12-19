#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "rmdir",
    summary: "remove an empty directory",
    usage: &["rmdir <path>"],
    commands: &[],
    examples: &["rmdir docs"],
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
        println!("rmdir no filesystem service");
        return;
    };
    match vfs.rmdir(path) {
        Ok(()) => println!("rmdir ok {path}"),
        Err(error) => println!("rmdir failed: {error:?}"),
    }
    vfs.disconnect();
}
