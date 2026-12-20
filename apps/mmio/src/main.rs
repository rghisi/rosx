#![no_std]

use usrlib::help;
use usrlib::help::Spec;
use usrlib::mmio::MmioWindow;
use usrlib::println;

const PROBE_BASE: usize = 0x1000_0000;
const PROBE_LEN: usize = 0x100;

const SPEC: Spec = Spec {
    name: "mmio",
    summary: "probe the platform MMIO pool with the UART window",
    usage: &["mmio"],
    commands: &[],
    examples: &[],
};

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    match MmioWindow::acquire(PROBE_BASE, PROBE_LEN) {
        Err(error) => {
            println!("mmio probe: acquire refused: {error}");
        }
        Ok(window) => {
            println!(
                "mmio probe: window at {:#x} len {:#x}",
                window.base(),
                window.len()
            );
        }
    }
}
