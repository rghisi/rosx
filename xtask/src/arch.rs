use std::path::PathBuf;

use crate::workspace_root;

pub const USER_APPS: [&str; 43] = ["pi", "randomd", "echo", "bulk", "pong", "ping", "mem", "ps", "vfsd", "vfs", "snake", "tetris", "conway", "threads", "waitset", "inputd", "ps2d", "stress", "bench", "fsbench", "atad", "blockd", "ata", "format", "mount", "attach", "rm", "cp", "mkdir", "rmdir", "pcid", "ne2kd", "pci", "ne2k", "arp", "ipd", "ip", "leaky", "ted", "init", "shell", "exiter", "spinner"];

pub const BOOTSTRAP_APPS: [&str; 9] = ["atad", "blockd", "attach", "mount", "vfsd", "inputd", "ps2d", "shell", "init"];

pub struct ArchSpec {
    pub name: &'static str,
    pub kernel_package: &'static str,
    pub kernel_target_spec: &'static str,
    pub user_target_spec: &'static str,
    pub kernel_dir_name: &'static str,
    pub kernel_binary: &'static str,
    pub user_dir_name: &'static str,
    pub boot: x86_runner::Arch,
    pub rom_apps: &'static [&'static str],
}

pub static X86_64: ArchSpec = ArchSpec {
    name: "x86_64",
    kernel_package: "rosx",
    kernel_target_spec: "arch/x86_64/rosx.json",
    user_target_spec: "arch/x86_64/rosx-user.json",
    kernel_dir_name: "rosx",
    kernel_binary: "rosx",
    user_dir_name: "rosx-user",
    boot: x86_runner::Arch::X86_64,
    rom_apps: &BOOTSTRAP_APPS,
};

pub static X86_32: ArchSpec = ArchSpec {
    name: "x86_32",
    kernel_package: "rosx-x86_32",
    kernel_target_spec: "arch/x86_32/rosx-i486.json",
    user_target_spec: "arch/x86_32/rosx-i486-user.json",
    kernel_dir_name: "rosx-i486",
    kernel_binary: "rosx-x86_32",
    user_dir_name: "rosx-i486-user",
    boot: x86_runner::Arch::X86_32,
    rom_apps: &BOOTSTRAP_APPS,
};

pub static ALL: [&ArchSpec; 2] = [&X86_64, &X86_32];

pub fn find(name: &str) -> Option<&'static ArchSpec> {
    ALL.into_iter().find(|spec| spec.name == name)
}

impl ArchSpec {
    pub fn kernel_elf(&self, profile: &str) -> PathBuf {
        workspace_root()
            .join("target")
            .join(self.kernel_dir_name)
            .join(profile)
            .join(self.kernel_binary)
    }

    pub fn user_release_dir(&self) -> PathBuf {
        workspace_root().join("target").join(self.user_dir_name).join("release")
    }

    pub fn rom_path(&self) -> PathBuf {
        workspace_root()
            .join("target")
            .join(self.user_dir_name)
            .join("rom.img")
    }
}

#[cfg(test)]
mod tests {
    use super::find;
    use super::X86_32;
    use super::X86_64;
    use crate::boot_disk::boot_disk_path;
    use crate::workspace_root;

    #[test]
    fn x86_64_build_facts_are_pinned() {
        assert_eq!(X86_64.name, "x86_64");
        assert_eq!(X86_64.kernel_package, "rosx");
        assert_eq!(X86_64.kernel_target_spec, "arch/x86_64/rosx.json");
        assert_eq!(X86_64.user_target_spec, "arch/x86_64/rosx-user.json");
        assert_eq!(X86_64.kernel_dir_name, "rosx");
        assert_eq!(X86_64.kernel_binary, "rosx");
        assert_eq!(X86_64.user_dir_name, "rosx-user");
        assert_eq!(X86_64.boot, x86_runner::Arch::X86_64);
        assert_eq!(
            X86_64.kernel_elf("release"),
            workspace_root()
                .join("target")
                .join("rosx")
                .join("release")
                .join("rosx")
        );
    }

    #[test]
    fn x86_32_build_facts_are_pinned() {
        assert_eq!(X86_32.name, "x86_32");
        assert_eq!(X86_32.kernel_package, "rosx-x86_32");
        assert_eq!(X86_32.kernel_target_spec, "arch/x86_32/rosx-i486.json");
        assert_eq!(X86_32.user_target_spec, "arch/x86_32/rosx-i486-user.json");
        assert_eq!(X86_32.kernel_dir_name, "rosx-i486");
        assert_eq!(X86_32.kernel_binary, "rosx-x86_32");
        assert_eq!(X86_32.user_dir_name, "rosx-i486-user");
        assert_eq!(X86_32.boot, x86_runner::Arch::X86_32);
        assert_eq!(
            X86_32.kernel_elf("release"),
            workspace_root()
                .join("target")
                .join("rosx-i486")
                .join("release")
                .join("rosx-x86_32")
        );
    }

    #[test]
    fn boot_disk_path_follows_the_kernel_dir_name_rule_under_target() {
        assert_eq!(
            boot_disk_path(&X86_64),
            workspace_root().join("target").join("rosx-boot-disk.img")
        );
        assert_eq!(
            boot_disk_path(&X86_32),
            workspace_root()
                .join("target")
                .join("rosx-i486-boot-disk.img")
        );
    }

    #[test]
    fn find_selects_each_registered_arch_by_name_and_rejects_unknown_names() {
        assert_eq!(find("x86_64").map(|spec| spec.name), Some("x86_64"));
        assert_eq!(find("x86_32").map(|spec| spec.name), Some("x86_32"));
        assert_eq!(find("m68k").map(|spec| spec.name), None);
        assert_eq!(find("").map(|spec| spec.name), None);
    }
}
