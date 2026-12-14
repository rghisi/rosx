use std::env;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arch {
    X86_64,
    X86_32,
}

impl Arch {
    pub fn current() -> Arch {
        Self::from_selection(env::var("ROSX_ARCH").ok().as_deref())
    }

    fn from_selection(value: Option<&str>) -> Arch {
        match value {
            None | Some("") | Some("x86_64") => Arch::X86_64,
            Some("x86_32") => Arch::X86_32,
            Some(value) => panic!(
                "ROSX_ARCH is set to '{value}'; valid values are: x86_64, x86_32"
            ),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Arch::X86_64 => "x86_64",
            Arch::X86_32 => "x86_32",
        }
    }

    pub fn boot(self) -> x86_runner::Arch {
        match self {
            Arch::X86_64 => x86_runner::Arch::X86_64,
            Arch::X86_32 => x86_runner::Arch::X86_32,
        }
    }

    pub fn kernel_manifest(self) -> &'static str {
        match self {
            Arch::X86_64 => "arch/x86_64/Cargo.toml",
            Arch::X86_32 => "arch/x86_32/Cargo.toml",
        }
    }

    pub fn kernel_target_spec(self) -> &'static str {
        match self {
            Arch::X86_64 => "arch/x86_64/rosx.json",
            Arch::X86_32 => "arch/x86_32/rosx-i486.json",
        }
    }

    pub fn kernel_dir_name(self) -> &'static str {
        match self {
            Arch::X86_64 => "rosx",
            Arch::X86_32 => "rosx-i486",
        }
    }

    pub fn kernel_binary(self) -> &'static str {
        match self {
            Arch::X86_64 => "rosx",
            Arch::X86_32 => "rosx-x86_32",
        }
    }

    pub fn user_dir_name(self) -> &'static str {
        match self {
            Arch::X86_64 => "rosx-user",
            Arch::X86_32 => "rosx-i486-user",
        }
    }
}

pub fn not_ported_to_x86_32() -> bool {
    if Arch::current() == Arch::X86_32 {
        eprintln!(
            "skipped on x86_32: not in the ported subset yet (see plans/x86_32-parity-plan.md)"
        );
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::Arch;

    #[test]
    fn unset_selection_defaults_to_x86_64() {
        assert_eq!(Arch::from_selection(None), Arch::X86_64);
    }

    #[test]
    fn empty_selection_defaults_to_x86_64() {
        assert_eq!(Arch::from_selection(Some("")), Arch::X86_64);
    }

    #[test]
    fn explicit_arch_names_select_the_matching_platform() {
        assert_eq!(Arch::from_selection(Some("x86_64")), Arch::X86_64);
        assert_eq!(Arch::from_selection(Some("x86_32")), Arch::X86_32);
    }

    #[test]
    #[should_panic(
        expected = "ROSX_ARCH is set to 'mips'; valid values are: x86_64, x86_32"
    )]
    fn unknown_selection_panics_with_the_full_valid_values_text() {
        Arch::from_selection(Some("mips"));
    }

    #[test]
    fn x86_64_kernel_facts_are_pinned() {
        assert_eq!(Arch::X86_64.name(), "x86_64");
        assert_eq!(Arch::X86_64.kernel_manifest(), "arch/x86_64/Cargo.toml");
        assert_eq!(Arch::X86_64.kernel_target_spec(), "arch/x86_64/rosx.json");
        assert_eq!(Arch::X86_64.kernel_dir_name(), "rosx");
        assert_eq!(Arch::X86_64.kernel_binary(), "rosx");
        assert_eq!(Arch::X86_64.user_dir_name(), "rosx-user");
    }

    #[test]
    fn x86_32_kernel_facts_are_pinned() {
        assert_eq!(Arch::X86_32.name(), "x86_32");
        assert_eq!(Arch::X86_32.kernel_manifest(), "arch/x86_32/Cargo.toml");
        assert_eq!(Arch::X86_32.kernel_target_spec(), "arch/x86_32/rosx-i486.json");
        assert_eq!(Arch::X86_32.kernel_dir_name(), "rosx-i486");
        assert_eq!(Arch::X86_32.kernel_binary(), "rosx-x86_32");
        assert_eq!(Arch::X86_32.user_dir_name(), "rosx-i486-user");
    }

    #[test]
    fn selection_maps_to_the_runner_boot_arch() {
        assert_eq!(Arch::X86_64.boot(), x86_runner::Arch::X86_64);
        assert_eq!(Arch::X86_32.boot(), x86_runner::Arch::X86_32);
    }

    #[test]
    fn the_unified_boot_disk_path_rule_agrees_with_the_runner() {
        let dir = tempfile::tempdir().expect("tempdir");
        for arch in [Arch::X86_64, Arch::X86_32] {
            let kernel = dir
                .path()
                .join("target")
                .join(arch.kernel_dir_name())
                .join("release")
                .join(arch.kernel_binary());
            std::fs::create_dir_all(kernel.parent().unwrap()).expect("kernel tree");
            let disk = dir
                .path()
                .join("target")
                .join(format!("{}-boot-disk.img", arch.kernel_dir_name()));
            std::fs::write(&disk, b"mbr").expect("boot disk");
            assert_eq!(
                x86_runner::run_medium(&kernel, arch.boot()).expect("the disk now exists"),
                disk
            );
        }
    }
}
