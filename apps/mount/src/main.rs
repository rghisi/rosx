#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "mount",
    summary: "mount a filesystem device at a directory",
    usage: &["mount <device-id> <dir>"],
    commands: &[],
    examples: &["mount ata0d0p0 mnt"],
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
    let [device, directory] = requested else {
        println!("{}", help::usage_error(&SPEC));
        return;
    };
    let Ok(vfs) = Vfs::connect() else {
        println!("mount no filesystem service");
        return;
    };
    match vfs.mount(device, directory) {
        Ok(()) => println!("mount ok device={device} dir={directory}"),
        Err(error) => println!("mount failed: {error:?}"),
    }
    vfs.disconnect();
}
