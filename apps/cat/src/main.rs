#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "cat",
    summary: "copy files or stdin to stdout",
    usage: &["cat <file>...", "cat (inside a pipeline: stdin to stdout)"],
    commands: &[],
    examples: &["cat notes.txt", "cat /bin/shell | wc"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let files = &arguments[1..];
    if files.is_empty() {
        copy_stdin();
    } else {
        copy_files(files);
    }
}

fn copy_stdin() {
    if usrlib::stdio::stdin_is_console() {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    }
    let mut reader = |buf: &mut [u8]| match usrlib::stdio::read(buf) {
        Ok(count) => Ok(count),
        Err(error) => {
            println!("cat cannot read stdin: {:?}", error);
            Err(())
        }
    };
    let mut writer = |bytes: &[u8]| usrlib::stdio::write(bytes);
    cat::copy(&mut reader, &mut writer);
}

fn copy_files(files: &[&'static str]) {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("cat no filesystem service: {:?}", error);
            return;
        }
    };
    for file in files {
        copy_one(&vfs, file);
    }
    vfs.disconnect();
}

fn copy_one(vfs: &Vfs, file: &str) {
    let mut source = match vfs.open(file, 0) {
        Ok(source) => source,
        Err(error) => {
            println!("cat cannot read {file}: {:?}", error);
            return;
        }
    };
    let mut reader = |buf: &mut [u8]| match source.read(buf) {
        Ok(count) => Ok(count),
        Err(error) => {
            println!("cat cannot read {file}: {:?}", error);
            Err(())
        }
    };
    let mut writer = |bytes: &[u8]| usrlib::stdio::write(bytes);
    cat::copy(&mut reader, &mut writer);
    if let Err(error) = source.close() {
        println!("cat cannot close {file}: {:?}", error);
    }
}
