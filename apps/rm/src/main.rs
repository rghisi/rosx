#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "rm",
    summary: "delete a file; destructive, the file is gone",
    usage: &["rm <path>"],
    commands: &[],
    examples: &["rm notes.txt"],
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
        println!("rm no filesystem service");
        return;
    };
    match vfs.delete(path) {
        Ok(()) => println!("rm ok {path}"),
        Err(error) => println!("rm failed: {error:?}"),
    }
    vfs.disconnect();
}
