use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use runner_core::BootMedium;
use runner_core::Capability;
use runner_core::FlowSupport;
use runner_core::ImageError;
use runner_core::PlatformFacts;
use runner_core::PlatformRunner;
use runner_core::SessionSpec;
use runner_core::UnsupportedRequest;

static RISCV64_FACTS: PlatformFacts = PlatformFacts {
    name: "riscv64",
    kernel_package: "riscv64",
    kernel_manifest: "arch/riscv/riscv64/Cargo.toml",
    kernel_target_spec: "arch/riscv/riscv64/rosx-riscv64.json",
    user_target_spec: "arch/riscv/riscv64/rosx-riscv64-user.json",
    kernel_dir_name: "rosx-riscv64",
    kernel_binary: "riscv64",
    user_dir_name: "rosx-riscv64-user",
};

fn rom_image(kernel_elf: &Path, facts: &PlatformFacts) -> Option<PathBuf> {
    let kernel_dir = kernel_elf.parent()?.parent()?;
    let target_dir = kernel_dir.parent()?;
    Some(target_dir.join(facts.user_dir_name).join("rom.img"))
}

pub struct RiscvRunner;

pub static RISCV64: RiscvRunner = RiscvRunner;

impl PlatformRunner for RiscvRunner {
    fn facts(&self) -> &PlatformFacts {
        &RISCV64_FACTS
    }

    fn resolve_boot_medium(&self, kernel_elf: &Path) -> Result<BootMedium, ImageError> {
        let initrd = rom_image(kernel_elf, self.facts()).ok_or_else(|| {
            ImageError::new(format!(
                "cannot derive the riscv64 ROM path from {}",
                kernel_elf.display()
            ))
        })?;
        if !initrd.is_file() {
            return Err(ImageError::new(format!(
                "the riscv64 ROM {} does not exist; run `cargo xtask build riscv64` first",
                initrd.display()
            )));
        }
        Ok(BootMedium::Kernel {
            elf: kernel_elf.to_path_buf(),
            initrd,
        })
    }

    fn interactive_data_disks(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn supports(&self, _capability: Capability) -> bool {
        false
    }

    fn flow_support(&self) -> FlowSupport {
        FlowSupport {
            user_apps: true,
            boot_disk: false,
            integration: false,
        }
    }

    fn qemu_command(&self, spec: &SessionSpec) -> Result<Command, UnsupportedRequest> {
        let (elf, initrd) = match &spec.boot {
            BootMedium::Kernel { elf, initrd } => (elf, initrd),
            BootMedium::Disk(disk) => {
                return Err(UnsupportedRequest::new(format!(
                    "riscv64 does not boot a disk image; asked for disk {}",
                    disk.display()
                )));
            }
        };
        if !spec.data_disks.is_empty() {
            let asked: Vec<String> = spec
                .data_disks
                .iter()
                .map(|disk| disk.display().to_string())
                .collect();
            return Err(UnsupportedRequest::new(format!(
                "riscv64 has no ATA disk controller; asked for data disks: {}",
                asked.join(", ")
            )));
        }
        if spec.nic.is_some() {
            return Err(UnsupportedRequest::new(
                "riscv64 has no NE2000 network card; asked for a NIC",
            ));
        }
        let mut command = Command::new("qemu-system-riscv64");
        command
            .arg("-machine")
            .arg("virt")
            .arg("-cpu")
            .arg("rv64")
            .arg("-smp")
            .arg("1")
            .arg("-m")
            .arg("256M")
            .arg("-display")
            .arg("none")
            .arg("-chardev")
            .arg("stdio,id=rosxcon,signal=off")
            .arg("-serial")
            .arg("chardev:rosxcon")
            .arg("-kernel")
            .arg(elf)
            .arg("-initrd")
            .arg(initrd)
            .arg("-no-reboot");
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use runner_core::Nic;

    fn args_of(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    fn kernel_spec(elf: &str, initrd: &str) -> SessionSpec {
        SessionSpec {
            mode: runner_core::LaunchMode::Headless,
            boot: BootMedium::Kernel {
                elf: PathBuf::from(elf),
                initrd: PathBuf::from(initrd),
            },
            data_disks: Vec::new(),
            nic: None,
        }
    }

    #[test]
    fn the_riscv64_build_facts_are_pinned() {
        let facts = RISCV64.facts();
        assert_eq!(facts.name, "riscv64");
        assert_eq!(facts.kernel_package, "riscv64");
        assert_eq!(facts.kernel_manifest, "arch/riscv/riscv64/Cargo.toml");
        assert_eq!(
            facts.kernel_target_spec,
            "arch/riscv/riscv64/rosx-riscv64.json"
        );
        assert_eq!(
            facts.user_target_spec,
            "arch/riscv/riscv64/rosx-riscv64-user.json"
        );
        assert_eq!(facts.kernel_dir_name, "rosx-riscv64");
        assert_eq!(facts.kernel_binary, "riscv64");
        assert_eq!(facts.user_dir_name, "rosx-riscv64-user");
    }

    #[test]
    fn the_pinned_command_vector_matches_the_plan_exactly() {
        let spec = kernel_spec("/tmp/pin-kernel.elf", "/tmp/pin-rom.img");
        let command = RISCV64
            .qemu_command(&spec)
            .expect("the kernel boot is the supported medium");
        assert_eq!(command.get_program(), "qemu-system-riscv64");
        assert_eq!(
            args_of(&command),
            vec![
                "-machine",
                "virt",
                "-cpu",
                "rv64",
                "-smp",
                "1",
                "-m",
                "256M",
                "-display",
                "none",
                "-chardev",
                "stdio,id=rosxcon,signal=off",
                "-serial",
                "chardev:rosxcon",
                "-kernel",
                "/tmp/pin-kernel.elf",
                "-initrd",
                "/tmp/pin-rom.img",
                "-no-reboot",
            ]
        );
    }

    #[test]
    fn the_command_never_claims_nographic_or_an_extra_serial() {
        let spec = kernel_spec("/tmp/pin-kernel.elf", "/tmp/pin-rom.img");
        let args = args_of(&RISCV64.qemu_command(&spec).expect("supported"));
        assert!(!args.iter().any(|arg| arg == "-nographic"));
        assert_eq!(args.iter().filter(|arg| *arg == "-serial").count(), 1);
    }

    #[test]
    fn a_disk_boot_is_refused_by_name() {
        let spec = SessionSpec {
            mode: runner_core::LaunchMode::Headless,
            boot: BootMedium::Disk(PathBuf::from("/tmp/pin-boot-disk.img")),
            data_disks: Vec::new(),
            nic: None,
        };
        let err = RISCV64
            .qemu_command(&spec)
            .expect_err("a disk boot is refused on riscv64");
        let message = err.to_string();
        assert!(
            message.contains("riscv64") && message.contains("/tmp/pin-boot-disk.img"),
            "the refusal must name the platform and the request: {message}"
        );
    }

    #[test]
    fn data_disks_and_nics_are_refused_by_name() {
        let mut spec = kernel_spec("/tmp/pin-kernel.elf", "/tmp/pin-rom.img");
        spec.data_disks = vec![PathBuf::from("/tmp/pin-hdd.img")];
        let err = RISCV64
            .qemu_command(&spec)
            .expect_err("a data disk is refused");
        assert!(
            err.to_string().contains("/tmp/pin-hdd.img"),
            "the refusal must name the request: {err}"
        );

        let mut spec = kernel_spec("/tmp/pin-kernel.elf", "/tmp/pin-rom.img");
        spec.nic = Some(Nic::Ne2kPci);
        let err = RISCV64
            .qemu_command(&spec)
            .expect_err("a NIC is refused");
        assert!(
            err.to_string().contains("NE2000"),
            "the refusal must name the card: {err}"
        );
    }

    #[test]
    fn no_capability_is_supported_and_no_data_disk_is_offered() {
        assert!(!RISCV64.supports(Capability::Ata));
        assert!(!RISCV64.supports(Capability::Ne2k));
        assert!(RISCV64.interactive_data_disks().is_empty());
    }

    #[test]
    fn the_m5_flow_supports_user_apps_but_no_disk_and_no_integration() {
        assert_eq!(
            RISCV64.flow_support(),
            FlowSupport {
                user_apps: true,
                boot_disk: false,
                integration: false,
            }
        );
    }

    #[test]
    fn the_rom_lives_under_the_user_dir_name_beside_the_kernel_tree() {
        let kernel = Path::new("/build/target/rosx-riscv64/release/riscv64");
        assert_eq!(
            rom_image(kernel, RISCV64.facts()),
            Some(PathBuf::from("/build/target/rosx-riscv64-user/rom.img"))
        );
        assert_eq!(rom_image(Path::new("/riscv64"), RISCV64.facts()), None);
    }

    #[test]
    fn resolve_boot_medium_answers_the_kernel_variant_once_the_rom_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let kernel = dir.path().join("target/rosx-riscv64/release/riscv64");
        std::fs::create_dir_all(kernel.parent().unwrap()).expect("kernel tree");

        let missing = match RISCV64.resolve_boot_medium(&kernel) {
            Ok(_) => panic!("no ROM exists yet must be refused"),
            Err(err) => err,
        };
        assert_eq!(
            missing.to_string(),
            format!(
                "the riscv64 ROM {} does not exist; run `cargo xtask build riscv64` first",
                dir
                    .path()
                    .join("target/rosx-riscv64-user/rom.img")
                    .display()
            )
        );

        let initrd = dir.path().join("target/rosx-riscv64-user/rom.img");
        std::fs::create_dir_all(initrd.parent().unwrap()).expect("rom tree");
        std::fs::write(&initrd, b"rom").expect("rom");
        match RISCV64
            .resolve_boot_medium(&kernel)
            .expect("the ROM now exists")
        {
            BootMedium::Kernel { elf, initrd } => {
                assert_eq!(elf, kernel);
                assert_eq!(initrd, dir.path().join("target/rosx-riscv64-user/rom.img"));
            }
            BootMedium::Disk(path) => panic!("riscv64 must answer a kernel, got {path:?}"),
        }
    }

    #[test]
    fn resolve_boot_medium_refuses_a_kernel_path_without_a_target_directory() {
        let missing = match RISCV64.resolve_boot_medium(Path::new("/riscv64")) {
            Ok(_) => panic!("a one-deep path has no target directory and must be refused"),
            Err(err) => err,
        };
        assert_eq!(
            missing.to_string(),
            "cannot derive the riscv64 ROM path from /riscv64"
        );
    }
}
