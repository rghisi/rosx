#![no_std]

use usrlib::println;
use usrlib::syscall::Syscall;

fn main() {
    if Syscall::ipc_bind("TCP").is_err() {
        println!("[TCPD] TCP not bound");
        return;
    }
    println!("[TCPD] bound TCP");
    loop {
        Syscall::sleep(1_000);
    }
}
