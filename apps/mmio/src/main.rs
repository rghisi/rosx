#![no_std]

use usrlib::mmio::MmioWindow;
use usrlib::println;

const PROBE_BASE: usize = 0x1000_0000;
const PROBE_LEN: usize = 0x100;

fn main() {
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
