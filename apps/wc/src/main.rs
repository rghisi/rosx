#![no_std]

extern crate alloc;

use usrlib::help;
use usrlib::help::Spec;
use usrlib::println;
use vfs_protocol::client::Vfs;

const SPEC: Spec = Spec {
    name: "wc",
    summary: "count lines, words and bytes, or print a content checksum",
    usage: &[
        "wc <file>...",
        "wc --checksum <file>...",
        "wc (inside a pipeline: stdin)",
    ],
    commands: &[],
    examples: &["wc /bin/shell", "wc --checksum /bin/mem", "cat /bin/shell | wc"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let checksum_mode = arguments.get(1).is_some_and(|argument| *argument == "--checksum");
    let files = if checksum_mode {
        &arguments[2..]
    } else {
        &arguments[1..]
    };
    if files.is_empty() {
        if checksum_mode {
            println!("{}", help::render(&SPEC, help::Topic::Overview));
        } else {
            count_stdin();
        }
    } else {
        count_files(files, checksum_mode);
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

fn count_files(files: &[&'static str], checksum_mode: bool) {
    let vfs = match Vfs::connect() {
        Ok(vfs) => vfs,
        Err(error) => {
            println!("wc no filesystem service: {:?}", error);
            return;
        }
    };
    for file in files {
        count_one(&vfs, file, checksum_mode);
    }
    vfs.disconnect();
}

fn count_one(vfs: &Vfs, file: &str, checksum_mode: bool) {
    let mut source = match vfs.open(file, 0) {
        Ok(source) => source,
        Err(error) => {
            println!("wc cannot read {file}: {:?}", error);
            return;
        }
    };
    let mut counter = wc::Counter::new();
    let mut digest = wc::Checksum::new();
    let mut chunk = [0u8; wc::COUNT_CHUNK_BYTES];
    let mut failed = false;
    loop {
        match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => {
                counter.feed(&chunk[..count]);
                if checksum_mode {
                    digest.feed(&chunk[..count]);
                }
            }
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
    if checksum_mode {
        println!("{} {:08x} {}", counts.bytes, digest.value(), file);
    } else {
        println!(
            "{} {} {} {}",
            counts.lines, counts.words, counts.bytes, file
        );
    }
}
