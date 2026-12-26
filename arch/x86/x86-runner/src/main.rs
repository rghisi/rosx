use std::path::PathBuf;

use runner_core::PlatformRunner;
use runner_core::SessionSpec;
use x86_runner::Arch;
use x86_runner::LaunchMode;
use x86_runner::X86_32;
use x86_runner::X86_64;
use x86_runner::X86_64_MMU;

fn main() {
    let mut args = std::env::args();
    args.next();
    let kernel_binary = PathBuf::from(args.next().expect("expected kernel binary path"));
    let arch = Arch::from_name(&args.next().expect("expected architecture name"))
        .expect("unsupported architecture");
    let no_run = args.any(|a| a == "--no-run");

    let runner: &dyn PlatformRunner = match arch {
        Arch::X86_64 => &X86_64,
        Arch::X86_64Mmu => &X86_64_MMU,
        Arch::X86_32 => &X86_32,
    };

    let boot = runner
        .resolve_boot_medium(&kernel_binary)
        .expect("failed to prepare boot medium");

    if !no_run {
        let session = SessionSpec {
            mode: LaunchMode::Interactive,
            boot,
            data_disks: runner.interactive_data_disks(),
            nic: None,
        };
        let mut command = runner
            .emulator_command(&session)
            .expect("the interactive x86 session is supported");
        let status = command.status().expect("failed to run QEMU");
        std::process::exit(status.code().unwrap_or(1));
    }
}
