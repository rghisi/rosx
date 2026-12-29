use std::path::{Path, PathBuf};
use std::process::Command;

use runner_core::BootMedium;
use runner_core::Capability;
use runner_core::FlowSupport;
use runner_core::Nic;
use runner_core::PlatformRunner;
use runner_core::SessionSpec;
use runner_core::UnsupportedRequest;

pub use runner_core::ImageError;
pub use runner_core::LaunchMode;
pub use runner_core::PlatformFacts;

pub mod chain;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X86_64,
    X86_64Mmu,
    X86_32,
}

impl Arch {
    pub fn name(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::X86_64Mmu => "x86_64-mmu",
            Arch::X86_32 => "x86_32",
        }
    }

    pub fn from_name(value: &str) -> Option<Arch> {
        match value {
            "x86_64" => Some(Arch::X86_64),
            "x86_64-mmu" => Some(Arch::X86_64Mmu),
            "x86_32" => Some(Arch::X86_32),
            _ => None,
        }
    }

    pub fn qemu_binary(self) -> &'static str {
        match self {
            Arch::X86_64 => "qemu-system-x86_64",
            Arch::X86_64Mmu => "qemu-system-x86_64",
            Arch::X86_32 => "qemu-system-i386",
        }
    }

    pub const fn facts(self) -> &'static PlatformFacts {
        match self {
            Arch::X86_64 => &X86_64_FACTS,
            Arch::X86_64Mmu => &X86_64_MMU_FACTS,
            Arch::X86_32 => &X86_32_FACTS,
        }
    }
}

static X86_64_FACTS: PlatformFacts = PlatformFacts {
    name: "x86_64",
    kernel_package: "rosx",
    kernel_manifest: "arch/x86/x86_64/Cargo.toml",
    kernel_target_spec: "arch/x86/x86_64/rosx.json",
    user_target_spec: "arch/x86/x86_64/rosx-user.json",
    kernel_dir_name: "rosx",
    kernel_binary: "rosx",
    user_dir_name: "rosx-user",
};

static X86_64_MMU_FACTS: PlatformFacts = PlatformFacts {
    name: "x86_64-mmu",
    kernel_package: "rosx-x86_64-mmu",
    kernel_manifest: "arch/x86/x86_64-mmu/Cargo.toml",
    kernel_target_spec: "arch/x86/x86_64-mmu/rosx-mmu.json",
    user_target_spec: "arch/x86/x86_64/rosx-user.json",
    kernel_dir_name: "rosx-mmu",
    kernel_binary: "rosx-x86_64-mmu",
    user_dir_name: "rosx-user",
};

static X86_32_FACTS: PlatformFacts = PlatformFacts {
    name: "x86_32",
    kernel_package: "rosx-x86_32",
    kernel_manifest: "arch/x86/x86_32/Cargo.toml",
    kernel_target_spec: "arch/x86/x86_32/rosx-i486.json",
    user_target_spec: "arch/x86/x86_32/rosx-i486-user.json",
    kernel_dir_name: "rosx-i486",
    kernel_binary: "rosx-x86_32",
    user_dir_name: "rosx-i486-user",
};

const HDD_IMAGE_BYTES: u64 = 50 * 1024 * 1024;
const HDD_IMAGE_NAME: &str = "rosx-hdd.img";

fn boot_disk_image(kernel_elf: &Path, facts: &PlatformFacts) -> Option<PathBuf> {
    let kernel_dir = kernel_elf.parent()?.parent()?;
    let target_dir = kernel_dir.parent()?;
    Some(facts.boot_disk_path(target_dir))
}

fn run_medium(kernel_elf: &Path, facts: &PlatformFacts) -> Result<PathBuf, ImageError> {
    let disk = boot_disk_image(kernel_elf, facts).ok_or_else(|| {
        ImageError::new(format!(
            "cannot derive the unified boot disk path from {}",
            kernel_elf.display()
        ))
    })?;
    if !disk.is_file() {
        return Err(ImageError::new(format!(
            "the {} boot medium {} does not exist; run `cargo xtask build {}` first",
            facts.name,
            disk.display(),
            facts.name
        )));
    }
    Ok(disk)
}

fn qemu_command(arch: Arch, disk: &Path, mode: LaunchMode) -> Command {
    let mut command = Command::new(arch.qemu_binary());
    if arch == Arch::X86_32 {
        command.args(["-cpu", "486"]);
    }
    command
        .arg("-drive")
        .arg(format!("if=none,id=rosxboot,format=raw,file={}", disk.display()));
    command
        .arg("-device")
        .arg("ide-hd,drive=rosxboot,bus=ide.0,unit=0,bootindex=1");
    command.arg("-debugcon").arg("stdio").arg("-no-reboot");
    match mode {
        LaunchMode::Interactive => {
            command.arg("-no-shutdown");
            if matches!(arch, Arch::X86_64 | Arch::X86_64Mmu) {
                command.args(["-d", "cpu_reset"]);
            }
        }
        LaunchMode::Headless => {
            command.arg("-display").arg("none");
        }
    }
    command
}

fn attach_ne2k_isa(command: &mut Command, multicast: &str) {
    command
        .arg("-netdev")
        .arg(format!("socket,id=rosxnet,mcast={multicast}"));
    command.arg("-device").arg(format!(
        "ne2k_isa,netdev=rosxnet,iobase=0x300,irq=9"
    ));
}

fn attach_ne2k_pci(command: &mut Command) {
    command.arg("-netdev").arg("user,id=rosxnet");
    command.arg("-device").arg("ne2k_pci,netdev=rosxnet");
}

fn attach_ne2k_pci_forward(command: &mut Command, host_port: u16, guest_port: u16) {
    command
        .arg("-netdev")
        .arg(format!(
            "user,id=rosxnet,hostfwd=tcp:127.0.0.1:{host_port}-:{guest_port}"
        ));
    command.arg("-device").arg("ne2k_pci,netdev=rosxnet");
}

pub struct X86Runner {
    arch: Arch,
}

pub static X86_64: X86Runner = X86Runner {
    arch: Arch::X86_64,
};

pub static X86_64_MMU: X86Runner = X86Runner {
    arch: Arch::X86_64Mmu,
};

pub static X86_32: X86Runner = X86Runner { arch: Arch::X86_32 };

impl PlatformRunner for X86Runner {
    fn facts(&self) -> &PlatformFacts {
        self.arch.facts()
    }

    fn resolve_boot_medium(&self, kernel_elf: &Path) -> Result<BootMedium, ImageError> {
        Ok(BootMedium::Disk(run_medium(kernel_elf, self.facts())?))
    }

    fn interactive_data_disks(&self) -> Vec<PathBuf> {
        persistent_hdd_data_disks()
    }

    fn supports(&self, _capability: Capability) -> bool {
        true
    }

    fn flow_support(&self) -> FlowSupport {
        FlowSupport { boot_disk: true }
    }

    fn emulator_command(&self, spec: &SessionSpec) -> Result<Command, UnsupportedRequest> {
        let boot_disk = match &spec.boot {
            BootMedium::Disk(disk) => disk,
            BootMedium::Kernel { elf, initrd } => {
                return Err(UnsupportedRequest::new(format!(
                    "{} does not boot a kernel ELF directly; asked for kernel {} with initrd {}",
                    self.facts().name,
                    elf.display(),
                    initrd.display()
                )));
            }
        };
        if spec.data_disks.len() > 1 {
            let asked: Vec<String> = spec
                .data_disks
                .iter()
                .map(|disk| disk.display().to_string())
                .collect();
            return Err(UnsupportedRequest::new(format!(
                "more than one data disk is not supported; asked for: {}",
                asked.join(", ")
            )));
        }
        if !spec.data_disks.is_empty() && !self.supports(Capability::Ata) {
            let asked: Vec<String> = spec
                .data_disks
                .iter()
                .map(|disk| disk.display().to_string())
                .collect();
            return Err(UnsupportedRequest::new(format!(
                "{} has no ATA disk controller; asked for data disks: {}",
                self.facts().name,
                asked.join(", ")
            )));
        }
        if spec.nic.is_some() && !self.supports(Capability::Ne2k) {
            return Err(UnsupportedRequest::new(format!(
                "{} has no NE2000 network card; asked for a NIC",
                self.facts().name
            )));
        }
        let mut command = qemu_command(self.arch, boot_disk, spec.mode);
        for disk in &spec.data_disks {
            command.arg("-drive").arg(hdd_drive_arg(disk));
        }
        match &spec.nic {
            Some(Nic::Ne2kIsa { multicast }) => attach_ne2k_isa(&mut command, multicast),
            Some(Nic::Ne2kPci) => attach_ne2k_pci(&mut command),
            Some(Nic::Ne2kPciForward {
                host_port,
                guest_port,
            }) => attach_ne2k_pci_forward(&mut command, *host_port, *guest_port),
            None => {}
        }
        Ok(command)
    }
}

fn persistent_hdd_image() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    ensure_hdd_image(&PathBuf::from(home).join("tmp"))
}

fn ensure_hdd_image(dir: &Path) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let image = dir.join(HDD_IMAGE_NAME);
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&image)
    {
        Ok(file) => {
            file.set_len(HDD_IMAGE_BYTES).ok()?;
            Some(image)
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Some(image),
        Err(_) => None,
    }
}

fn hdd_drive_arg(image: &Path) -> String {
    format!(
        "if=ide,index=1,media=disk,format=raw,file={}",
        image.display()
    )
}

fn persistent_hdd_data_disks() -> Vec<PathBuf> {
    match persistent_hdd_image() {
        Some(image) => vec![image],
        None => {
            eprintln!("note: persistent 50MB hard disk not attached (HOME unset or $HOME/tmp unwritable)");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_of(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn contains(args: &[String], flag: &str) -> bool {
        args.iter().any(|arg| arg == flag)
    }

    fn contains_pair(args: &[String], flag: &str, value: &str) -> bool {
        args.windows(2).any(|pair| pair[0] == flag && pair[1] == value)
    }

    #[test]
    fn parses_every_arch_name() {
        assert_eq!(Arch::from_name("x86_64"), Some(Arch::X86_64));
        assert_eq!(Arch::from_name("x86_64-mmu"), Some(Arch::X86_64Mmu));
        assert_eq!(Arch::from_name("x86_32"), Some(Arch::X86_32));
        assert_eq!(Arch::X86_64.name(), "x86_64");
        assert_eq!(Arch::X86_64Mmu.name(), "x86_64-mmu");
        assert_eq!(Arch::X86_32.name(), "x86_32");
    }

    #[test]
    fn rejects_unknown_arch_names() {
        assert_eq!(Arch::from_name("m68k"), None);
        assert_eq!(Arch::from_name(""), None);
    }

    #[test]
    fn run_medium_refuses_a_missing_unified_disk_with_the_pinned_text() {
        for (arch, kernel, expected) in [
            (
                Arch::X86_64,
                "/build/target/rosx/release/rosx",
                "the x86_64 boot medium /build/target/rosx-boot-disk.img does not exist; \
                 run `cargo xtask build x86_64` first",
            ),
            (
                Arch::X86_64Mmu,
                "/build/target/rosx-mmu/release/rosx-x86_64-mmu",
                "the x86_64-mmu boot medium /build/target/rosx-mmu-boot-disk.img does not exist; \
                 run `cargo xtask build x86_64-mmu` first",
            ),
            (
                Arch::X86_32,
                "/build/target/rosx-i486/release/rosx-x86_32",
                "the x86_32 boot medium /build/target/rosx-i486-boot-disk.img does not exist; \
                 run `cargo xtask build x86_32` first",
            ),
        ] {
            let missing = run_medium(Path::new(kernel), arch.facts())
                .expect_err("no disk exists under /build");
            assert_eq!(missing.to_string(), expected);
        }
    }

    #[test]
    fn run_medium_refuses_a_kernel_path_without_a_target_directory() {
        let missing = run_medium(Path::new("/rosx"), Arch::X86_64.facts())
            .expect_err("a one-deep path has no target directory");
        assert_eq!(
            missing.to_string(),
            "cannot derive the unified boot disk path from /rosx"
        );
    }

    #[test]
    fn run_medium_runs_every_arch_from_the_unified_disk() {
        let dir = tempfile::tempdir().expect("tempdir");
        for (arch, kernel_relative, disk_relative) in [
            (
                Arch::X86_64,
                "target/rosx/release/rosx",
                "target/rosx-boot-disk.img",
            ),
            (
                Arch::X86_64Mmu,
                "target/rosx-mmu/release/rosx-x86_64-mmu",
                "target/rosx-mmu-boot-disk.img",
            ),
            (
                Arch::X86_32,
                "target/rosx-i486/release/rosx-x86_32",
                "target/rosx-i486-boot-disk.img",
            ),
        ] {
            let kernel = dir.path().join(kernel_relative);
            std::fs::create_dir_all(kernel.parent().unwrap()).expect("kernel tree");
            let disk = dir.path().join(disk_relative);
            std::fs::write(&disk, b"mbr").expect("boot disk");
            assert_eq!(run_medium(&kernel, arch.facts()).expect("the disk now exists"), disk);
        }
    }

    #[test]
    fn interactive_x86_64_ports_use_the_window_and_keep_reset_diagnostics() {
        for (arch, disk) in [
            (Arch::X86_64, "/tmp/rosx-boot-disk.img"),
            (Arch::X86_64Mmu, "/tmp/rosx-mmu-boot-disk.img"),
        ] {
            let command = qemu_command(arch, Path::new(disk), LaunchMode::Interactive);
            assert_eq!(command.get_program(), "qemu-system-x86_64");
            let args = args_of(&command);
            assert!(contains_pair(
                &args,
                "-drive",
                &format!("if=none,id=rosxboot,format=raw,file={disk}")
            ));
            assert!(contains_pair(
                &args,
                "-device",
                "ide-hd,drive=rosxboot,bus=ide.0,unit=0,bootindex=1"
            ));
            assert!(contains(&args, "-no-shutdown"));
            assert!(contains(&args, "-d"));
            assert!(!contains(&args, "-display"));
            assert!(!contains(&args, "-cpu"));
        }
    }

    #[test]
    fn interactive_x86_32_uses_the_window_without_reset_diagnostics() {
        let command = qemu_command(
            Arch::X86_32,
            Path::new("/tmp/rosx-i486-boot-disk.img"),
            LaunchMode::Interactive,
        );
        assert_eq!(command.get_program(), "qemu-system-i386");
        let args = args_of(&command);
        assert!(contains_pair(
            &args,
            "-drive",
            "if=none,id=rosxboot,format=raw,file=/tmp/rosx-i486-boot-disk.img"
        ));
        assert!(contains_pair(
            &args,
            "-device",
            "ide-hd,drive=rosxboot,bus=ide.0,unit=0,bootindex=1"
        ));
        assert!(!contains(&args, "-kernel"));
        assert!(contains(&args, "-no-shutdown"));
        assert!(contains_pair(&args, "-cpu", "486"));
        assert!(!contains(&args, "cpu_reset"));
        assert!(!contains(&args, "-display"));
    }

    #[test]
    fn boot_disk_image_lives_in_the_target_directory_beside_the_kernel_tree() {
        let kernel = Path::new("/build/target/rosx/release/rosx");
        assert_eq!(
            boot_disk_image(kernel, Arch::X86_64.facts()),
            Some(PathBuf::from("/build/target/rosx-boot-disk.img"))
        );
        let kernel_mmu = Path::new("/build/target/rosx-mmu/release/rosx-x86_64-mmu");
        assert_eq!(
            boot_disk_image(kernel_mmu, Arch::X86_64Mmu.facts()),
            Some(PathBuf::from("/build/target/rosx-mmu-boot-disk.img"))
        );
        let kernel32 = Path::new("/build/target/rosx-i486/release/rosx-x86_32");
        assert_eq!(
            boot_disk_image(kernel32, Arch::X86_32.facts()),
            Some(PathBuf::from("/build/target/rosx-i486-boot-disk.img"))
        );
    }

    #[test]
    fn hdd_image_is_created_at_exact_size_and_never_reopened_shrinking() {
        let dir = tempfile::tempdir().expect("tempdir");
        let image = ensure_hdd_image(dir.path()).expect("image must provision");
        assert_eq!(image.file_name().unwrap(), HDD_IMAGE_NAME);
        assert_eq!(std::fs::metadata(&image).unwrap().len(), HDD_IMAGE_BYTES);
        std::fs::write(&image, b"survives").expect("write marker");
        let again = ensure_hdd_image(dir.path()).expect("second call must return same path");
        assert_eq!(again, image);
        assert_eq!(std::fs::read(&image).unwrap(), b"survives");
    }

    #[test]
    fn hdd_drive_arg_pins_the_secondary_ide_address() {
        assert_eq!(
            hdd_drive_arg(Path::new("/home/dev/tmp/rosx-hdd.img")),
            "if=ide,index=1,media=disk,format=raw,file=/home/dev/tmp/rosx-hdd.img"
        );
    }

    fn boot_drive_arg(disk: &str) -> String {
        format!("if=none,id=rosxboot,format=raw,file={disk}")
    }

    const BOOT_DEVICE: &str = "ide-hd,drive=rosxboot,bus=ide.0,unit=0,bootindex=1";

    fn core_launch_args(disk: &str) -> Vec<String> {
        vec![
            "-drive".to_string(),
            boot_drive_arg(disk),
            "-device".to_string(),
            BOOT_DEVICE.to_string(),
            "-debugcon".to_string(),
            "stdio".to_string(),
            "-no-reboot".to_string(),
        ]
    }

    #[test]
    fn pinned_full_vector_interactive_x86_64() {
        let disk = "/tmp/pin-rosx-boot-disk.img";
        let command = qemu_command(Arch::X86_64, Path::new(disk), LaunchMode::Interactive);
        assert_eq!(command.get_program(), "qemu-system-x86_64");
        let mut expected = core_launch_args(disk);
        expected.extend(["-no-shutdown", "-d", "cpu_reset"].map(String::from));
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn pinned_full_vector_interactive_x86_64_mmu() {
        let disk = "/tmp/pin-rosx-mmu-boot-disk.img";
        let command = qemu_command(Arch::X86_64Mmu, Path::new(disk), LaunchMode::Interactive);
        assert_eq!(command.get_program(), "qemu-system-x86_64");
        let mut expected = core_launch_args(disk);
        expected.extend(["-no-shutdown", "-d", "cpu_reset"].map(String::from));
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn pinned_full_vector_headless_x86_64_mmu() {
        let disk = "/tmp/pin-rosx-mmu-boot-disk.img";
        let command = qemu_command(Arch::X86_64Mmu, Path::new(disk), LaunchMode::Headless);
        assert_eq!(command.get_program(), "qemu-system-x86_64");
        let mut expected = core_launch_args(disk);
        expected.extend(["-display", "none"].map(String::from));
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn pinned_full_vector_interactive_x86_32() {
        let disk = "/tmp/pin-rosx-i486-boot-disk.img";
        let command = qemu_command(Arch::X86_32, Path::new(disk), LaunchMode::Interactive);
        assert_eq!(command.get_program(), "qemu-system-i386");
        let mut expected = vec!["-cpu".to_string(), "486".to_string()];
        expected.extend(core_launch_args(disk));
        expected.push("-no-shutdown".to_string());
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn pinned_full_vector_headless_x86_64() {
        let disk = "/tmp/pin-rosx-boot-disk.img";
        let command = qemu_command(Arch::X86_64, Path::new(disk), LaunchMode::Headless);
        assert_eq!(command.get_program(), "qemu-system-x86_64");
        let mut expected = core_launch_args(disk);
        expected.extend(["-display", "none"].map(String::from));
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn pinned_full_vector_headless_x86_32() {
        let disk = "/tmp/pin-rosx-i486-boot-disk.img";
        let command = qemu_command(Arch::X86_32, Path::new(disk), LaunchMode::Headless);
        assert_eq!(command.get_program(), "qemu-system-i386");
        let mut expected = vec!["-cpu".to_string(), "486".to_string()];
        expected.extend(core_launch_args(disk));
        expected.extend(["-display", "none"].map(String::from));
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn pinned_full_vector_ne2k_isa_attach() {
        let mut command = Command::new("qemu-system-x86_64");
        attach_ne2k_isa(&mut command, "239.255.0.1");
        assert_eq!(
            args_of(&command),
            vec![
                "-netdev",
                "socket,id=rosxnet,mcast=239.255.0.1",
                "-device",
                "ne2k_isa,netdev=rosxnet,iobase=0x300,irq=9"
            ]
        );
    }

    #[test]
    fn pinned_full_vector_ne2k_pci_attach() {
        let mut command = Command::new("qemu-system-x86_64");
        attach_ne2k_pci(&mut command);
        assert_eq!(
            args_of(&command),
            vec!["-netdev", "user,id=rosxnet", "-device", "ne2k_pci,netdev=rosxnet"]
        );
    }

    fn session_spec(
        mode: LaunchMode,
        boot_disk: &str,
        data_disks: &[&str],
        nic: Option<Nic>,
    ) -> SessionSpec {
        SessionSpec {
            mode,
            boot: BootMedium::Disk(PathBuf::from(boot_disk)),
            data_disks: data_disks.iter().map(|disk| PathBuf::from(*disk)).collect(),
            nic,
        }
    }

    #[test]
    fn trait_path_reproduces_the_pinned_vectors_for_every_arch_and_mode() {
        for (runner, arch) in [
            (&X86_64, Arch::X86_64),
            (&X86_64_MMU, Arch::X86_64Mmu),
            (&X86_32, Arch::X86_32),
        ] {
            let disk = "/tmp/pin-rosx-boot-disk.img";
            for (mode, tail) in [
                (
                    LaunchMode::Interactive,
                    if arch == Arch::X86_32 {
                        vec!["-no-shutdown"]
                    } else {
                        vec!["-no-shutdown", "-d", "cpu_reset"]
                    },
                ),
                (LaunchMode::Headless, vec!["-display", "none"]),
            ] {
                let spec = session_spec(mode, disk, &[], None);
                let command = runner
                    .emulator_command(&spec)
                    .expect("the base session is supported");
                assert_eq!(command.get_program(), arch.qemu_binary());
                let mut expected = Vec::new();
                if arch == Arch::X86_32 {
                    expected.extend(["-cpu".to_string(), "486".to_string()]);
                }
                expected.extend(core_launch_args(disk));
                expected.extend(tail.into_iter().map(String::from));
                assert_eq!(args_of(&command), expected);
            }
        }
    }

    #[test]
    fn trait_path_puts_the_first_data_disk_at_ide_index_1() {
        let disk = "/tmp/pin-rosx-boot-disk.img";
        let spec = session_spec(LaunchMode::Headless, disk, &["/tmp/pin-hdd.img"], None);
        let command = X86_64.emulator_command(&spec).expect("one data disk is supported");
        let mut expected = core_launch_args(disk);
        expected.extend(["-display".to_string(), "none".to_string()]);
        expected.extend([
            "-drive".to_string(),
            hdd_drive_arg(Path::new("/tmp/pin-hdd.img")),
        ]);
        assert_eq!(args_of(&command), expected);
    }

    #[test]
    fn trait_path_attaches_both_nic_models() {
        let disk = "/tmp/pin-rosx-boot-disk.img";
        let mut base = core_launch_args(disk);
        base.extend(["-display".to_string(), "none".to_string()]);

        let isa = X86_64
            .emulator_command(&session_spec(
                LaunchMode::Headless,
                disk,
                &[],
                Some(Nic::Ne2kIsa {
                    multicast: "239.255.0.1".to_string(),
                }),
            ))
            .expect("the isa nic is supported");
        let mut expected_isa = base.clone();
        expected_isa.extend([
            "-netdev".to_string(),
            "socket,id=rosxnet,mcast=239.255.0.1".to_string(),
            "-device".to_string(),
            "ne2k_isa,netdev=rosxnet,iobase=0x300,irq=9".to_string(),
        ]);
        assert_eq!(args_of(&isa), expected_isa);

        let pci = X86_64
            .emulator_command(&session_spec(
                LaunchMode::Headless,
                disk,
                &[],
                Some(Nic::Ne2kPci),
            ))
            .expect("the pci nic is supported");
        let mut expected_pci = base;
        expected_pci.extend([
            "-netdev".to_string(),
            "user,id=rosxnet".to_string(),
            "-device".to_string(),
            "ne2k_pci,netdev=rosxnet".to_string(),
        ]);
        assert_eq!(args_of(&pci), expected_pci);
    }

    #[test]
    fn the_forward_nic_pins_its_hostfwd_line() {
        let command = X86_64
            .emulator_command(&session_spec(
                LaunchMode::Headless,
                "/tmp/pin-rosx-boot-disk.img",
                &[],
                Some(Nic::Ne2kPciForward {
                    host_port: 1_8080,
                    guest_port: 8080,
                }),
            ))
            .expect("the forward nic is supported");
        let args = args_of(&command);
        assert!(
            contains_pair(
                &args,
                "-netdev",
                "user,id=rosxnet,hostfwd=tcp:127.0.0.1:18080-:8080"
            ),
            "the hostfwd line must pin host and guest port: {args:?}"
        );
        assert!(
            contains_pair(&args, "-device", "ne2k_pci,netdev=rosxnet"),
            "the card stays a ne2k_pci on the same netdev: {args:?}"
        );
    }

    #[test]
    fn trait_path_refuses_a_second_data_disk_by_name() {
        let spec = session_spec(
            LaunchMode::Headless,
            "/tmp/pin-rosx-boot-disk.img",
            &["/tmp/pin-hdd-a.img", "/tmp/pin-hdd-b.img"],
            None,
        );
        let err = X86_64
            .emulator_command(&spec)
            .expect_err("a second data disk is refused");
        let message = err.to_string();
        assert!(
            message.contains("more than one data disk")
                && message.contains("/tmp/pin-hdd-a.img")
                && message.contains("/tmp/pin-hdd-b.img"),
            "the refusal must name the request: {message}"
        );
    }

    #[test]
    fn trait_path_refuses_a_direct_kernel_boot_by_name() {
        let spec = SessionSpec {
            mode: LaunchMode::Headless,
            boot: BootMedium::Kernel {
                elf: PathBuf::from("/tmp/pin-kernel.elf"),
                initrd: PathBuf::from("/tmp/pin-rom.img"),
            },
            data_disks: Vec::new(),
            nic: None,
        };
        for runner in [&X86_64, &X86_64_MMU, &X86_32] {
            let err = runner
                .emulator_command(&spec)
                .expect_err("a direct kernel boot is refused on x86");
            let message = err.to_string();
            assert!(
                message.contains(runner.facts().name)
                    && message.contains("/tmp/pin-kernel.elf")
                    && message.contains("/tmp/pin-rom.img"),
                "the refusal must name the platform and the request: {message}"
            );
        }
    }

    #[test]
    fn the_trait_resolves_the_unified_disk_as_the_boot_medium() {
        let dir = tempfile::tempdir().expect("tempdir");
        let kernel = dir.path().join("target/rosx/release/rosx");
        std::fs::create_dir_all(kernel.parent().unwrap()).expect("kernel tree");
        let disk = dir.path().join("target/rosx-boot-disk.img");
        std::fs::write(&disk, b"mbr").expect("boot disk");
        match X86_64
            .resolve_boot_medium(&kernel)
            .expect("the disk now exists")
        {
            BootMedium::Disk(path) => assert_eq!(path, disk),
            BootMedium::Kernel { .. } => panic!("x86 must resolve the unified disk, not a kernel"),
        }
    }

    #[test]
    fn every_x86_runner_supports_every_declared_capability() {
        for runner in [&X86_64, &X86_64_MMU, &X86_32] {
            assert!(runner.supports(Capability::Ata), "{} lost Ata", runner.facts().name);
            assert!(runner.supports(Capability::Ne2k), "{} lost Ne2k", runner.facts().name);
        }
    }

    #[test]
    fn every_x86_runner_runs_the_full_flow() {
        for runner in [&X86_64, &X86_64_MMU, &X86_32] {
            assert_eq!(
                runner.flow_support(),
                FlowSupport { boot_disk: true },
                "{} flow moved",
                runner.facts().name
            );
        }
    }

    #[test]
    fn interactive_default_matches_the_launch_sequence_exactly() {
        for (runner, arch) in [
            (&X86_64, Arch::X86_64),
            (&X86_64_MMU, Arch::X86_64Mmu),
            (&X86_32, Arch::X86_32),
        ] {
            let disk = "/tmp/pin-rosx-boot-disk.img";
            let hdd = "/tmp/pin-rosx-hdd.img";
            let spec = session_spec(
                LaunchMode::Interactive,
                disk,
                &[hdd],
                Some(Nic::Ne2kPci),
            );
            let command = runner
                .emulator_command(&spec)
                .expect("the interactive default is supported");

            let mut today = qemu_command(arch, Path::new(disk), LaunchMode::Interactive);
            today.arg("-drive").arg(hdd_drive_arg(Path::new(hdd)));
            attach_ne2k_pci(&mut today);
            assert_eq!(args_of(&command), args_of(&today));
        }
    }

    #[test]
    fn headless_launches_suppress_the_window_and_parking() {
        for arch in [Arch::X86_64, Arch::X86_64Mmu, Arch::X86_32] {
            let args = args_of(&qemu_command(
                arch,
                Path::new("/tmp/boot-disk.img"),
                LaunchMode::Headless,
            ));
            assert!(contains(&args, "-display"), "{arch:?} lost -display");
            assert!(
                !contains(&args, "-no-shutdown"),
                "{arch:?} headless must let triple-faults exit QEMU"
            );
            assert!(contains(&args, "-debugcon"));
            assert!(contains(&args, "-no-reboot"));
            match arch {
                Arch::X86_32 => assert!(contains_pair(&args, "-cpu", "486")),
                Arch::X86_64 | Arch::X86_64Mmu => assert!(!contains(&args, "-cpu")),
            }
        }
    }
}
