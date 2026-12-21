#![no_std]

use system::io::IoSpace;
use usrlib::help;
use usrlib::help::Spec;
use usrlib::io::IoWindow;
use usrlib::println;

const PROBE_BASE: usize = 0x1000_0000;
const PROBE_LEN: usize = 0x100;

const SPEC: Spec = Spec {
    name: "mmio",
    summary: "probe the platform I/O pool at a range",
    usage: &["mmio", "mmio <base> <len>"],
    commands: &[],
    examples: &["mmio 0x1f0 0x8"],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let requested: &[&str] = if arguments.len() > 1 {
        &arguments[1..]
    } else {
        &[]
    };
    let (base, len) = match requested {
        [] => (PROBE_BASE, PROBE_LEN),
        [base, len] => match (parse_number(base), parse_number(len)) {
            (Some(base), Some(len)) => (base, len),
            _ => {
                println!("{}", help::render(&SPEC, help::Topic::Overview));
                return;
            }
        },
        _ => {
            println!("{}", help::render(&SPEC, help::Topic::Overview));
            return;
        }
    };
    match IoWindow::acquire(base, len) {
        Err(error) => {
            println!("mmio probe: acquire refused: {error}");
        }
        Ok(window) => {
            let space = match window.space() {
                IoSpace::Port => "port",
                IoSpace::Memory => "memory",
            };
            println!(
                "mmio probe: window at {:#x} len {:#x} space {space}",
                window.base(),
                window.len()
            );
        }
    }
}

fn parse_number(text: &str) -> Option<usize> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        text.parse::<usize>().ok()
    }
}
