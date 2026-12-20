#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "format",
    summary: "create an empty FAT filesystem on a device; destructive, every byte of the device is rewritten",
    usage: &["format <device-id>"],
    commands: &[],
    examples: &["format ata0d0p1"],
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
    let Some(device) = requested.first().copied() else {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    };
    let Ok(vfs) = Vfs::connect() else {
        println!("format no filesystem service");
        return;
    };
    match vfs.format(device) {
        Ok(()) => println!("format ok device={device}"),
        Err(error) => println!("format failed: {error:?}"),
    }
    vfs.disconnect();
}
