#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "wc",
    summary: "count lines, words and bytes in files or stdin",
    usage: &["wc <file>...", "wc (inside a pipeline: stdin)"],
    commands: &[],
    examples: &["wc /bin/shell", "cat /bin/shell | wc"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let files = &arguments[1..];
    if files.is_empty() {
        count_stdin();
    } else {
        count_files(files);
    }
}

fn count_stdin() {
    if usrlib::stdio::stdin_is_console() {
        println!("{}", help::render(&SPEC, help::Topic::Overview));
        return;
    }
    let mut counter = wc::Counter::new();
    let mut chunk = [0u8; wc::COUNT_CHUNK_BYTES];
    loop {
        match usrlib::stdio::read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => counter.feed(&chunk[..count]),
            Err(error) => {
                println!("wc cannot read stdin: {:?}", error);
                return;
            }
        }
    }
    let counts = counter.counts();
    println!("{} {} {}", counts.lines, counts.words, counts.bytes);
}

fn count_files(files: &[&'static str]) {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("wc no filesystem service: {:?}", error);
            return;
        }
    };
    for file in files {
        count_one(&vfs, file);
    }
    vfs.disconnect();
}

fn count_one(vfs: &Vfs, file: &str) {
    let mut source = match vfs.open(file, 0) {
        Ok(source) => source,
        Err(error) => {
            println!("wc cannot read {file}: {:?}", error);
            return;
        }
    };
    let mut counter = wc::Counter::new();
    let mut chunk = [0u8; wc::COUNT_CHUNK_BYTES];
    let mut failed = false;
    loop {
        match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => counter.feed(&chunk[..count]),
            Err(error) => {
                println!("wc cannot read {file}: {:?}", error);
                failed = true;
                break;
            }
        }
    }
    if let Err(error) = source.close() {
        println!("wc cannot close {file}: {:?}", error);
    }
    if failed {
        return;
    }
    let counts = counter.counts();
    println!(
        "{} {} {} {}",
        counts.lines, counts.words, counts.bytes, file
    );
}
