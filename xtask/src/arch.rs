use std::ops::Deref;
use std::path::PathBuf;
use std::sync::OnceLock;

use runner_core::{PlatformFacts, PlatformRunner};
use system::boot_disk::{PSX_APPS, PSX_ROM_APPS, RISCV64_APPS};

use crate::workspace_root;

pub const USER_APPS: [&str; 58] = ["pi", "randomd", "echo", "bulk", "pong", "ping", "mem", "ps", "ipc", "vfsd", "vfs", "snake", "tetris", "conway", "threads", "syncprb", "waitset", "inputd", "ps2d", "uartd", "sio1d", "stress", "bench", "fsbench", "atad", "cdd", "blockd", "ata", "format", "mount", "attach", "rm", "cp", "mkdir", "rmdir", "cat", "wc", "pcid", "ne2kd", "pci", "ne2k", "arp", "ipd", "ip", "tcpd", "tcp", "httpd", "evhttpd", "poolhttp", "leaky", "ipcprobe", "ted", "init", "shell", "exiter", "spinner", "mmio", "faultprb"];

pub const BOOTSTRAP_APPS: [&str; 9] = ["atad", "blockd", "attach", "mount", "vfsd", "inputd", "ps2d", "shell", "init"];
pub struct ArchSpec {
    pub facts: &'static PlatformFacts,
    pub rom_apps: &'static [&'static str],
    pub disc_apps: &'static [&'static str],
}

impl Deref for ArchSpec {
    type Target = PlatformFacts;

    fn deref(&self) -> &PlatformFacts {
        self.facts
    }
}

static ALL_SPECS: OnceLock<Vec<ArchSpec>> = OnceLock::new();

fn spec_of(runner: &'static dyn PlatformRunner) -> ArchSpec {
    let facts = runner.facts();
    match (runner.flow_support().boot_disk, facts.name) {
        (true, _) => ArchSpec {
            rom_apps: &BOOTSTRAP_APPS,
            disc_apps: &[],
            facts,
        },
        (false, "psx") => ArchSpec {
            rom_apps: &PSX_ROM_APPS,
            disc_apps: &PSX_APPS,
            facts,
        },
        (false, _) => ArchSpec {
            rom_apps: &RISCV64_APPS,
            disc_apps: &[],
            facts,
        },
    }
}

pub fn all_specs() -> &'static [ArchSpec] {
    ALL_SPECS.get_or_init(|| {
        runner_registry::all()
            .iter()
            .copied()
            .map(|runner| spec_of(runner))
            .collect()
    })
}

pub fn find(name: &str) -> Option<&'static ArchSpec> {
    all_specs().iter().find(|spec| spec.name == name)
}

pub fn x86_64() -> &'static ArchSpec {
    find("x86_64").expect("x86_64 is a registered arch")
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

    pub fn disc_path(&self) -> PathBuf {
        workspace_root()
            .join("target")
            .join(self.user_dir_name)
            .join("disc.iso")
    }
}

#[cfg(test)]
mod tests {
    use super::all_specs;
    use super::find;
    use super::x86_64;
    use crate::boot_disk::boot_disk_path;
    use crate::workspace_root;

    fn x86_32() -> &'static super::ArchSpec {
        find("x86_32").expect("x86_32 is a registered arch")
    }

    #[test]
    fn x86_64_build_facts_are_pinned() {
        assert_eq!(x86_64().name, "x86_64");
        assert_eq!(x86_64().kernel_package, "rosx");
        assert_eq!(x86_64().kernel_target_spec, "arch/x86/x86_64/rosx.json");
        assert_eq!(x86_64().user_target_spec, "arch/x86/x86_64/rosx-user.json");
        assert_eq!(x86_64().kernel_dir_name, "rosx");
        assert_eq!(x86_64().kernel_binary, "rosx");
        assert_eq!(x86_64().user_dir_name, "rosx-user");
        assert_eq!(
            x86_64().kernel_elf("release"),
            workspace_root()
                .join("target")
                .join("rosx")
                .join("release")
                .join("rosx")
        );
    }

    #[test]
    fn x86_32_build_facts_are_pinned() {
        assert_eq!(x86_32().name, "x86_32");
        assert_eq!(x86_32().kernel_package, "rosx-x86_32");
        assert_eq!(x86_32().kernel_target_spec, "arch/x86/x86_32/rosx-i486.json");
        assert_eq!(x86_32().user_target_spec, "arch/x86/x86_32/rosx-i486-user.json");
        assert_eq!(x86_32().kernel_dir_name, "rosx-i486");
        assert_eq!(x86_32().kernel_binary, "rosx-x86_32");
        assert_eq!(x86_32().user_dir_name, "rosx-i486-user");
        assert_eq!(
            x86_32().kernel_elf("release"),
            workspace_root()
                .join("target")
                .join("rosx-i486")
                .join("release")
                .join("rosx-x86_32")
        );
    }

    #[test]
    fn x86_64_mmu_build_facts_are_pinned() {
        let twin = find("x86_64-mmu").expect("x86_64-mmu is a registered arch");
        assert_eq!(twin.name, "x86_64-mmu");
        assert_eq!(twin.kernel_package, "rosx-x86_64-mmu");
        assert_eq!(twin.kernel_manifest, "arch/x86/x86_64-mmu/Cargo.toml");
        assert_eq!(twin.kernel_target_spec, "arch/x86/x86_64-mmu/rosx-mmu.json");
        assert_eq!(twin.user_target_spec, "arch/x86/x86_64/rosx-user.json");
        assert_eq!(twin.kernel_dir_name, "rosx-mmu");
        assert_eq!(twin.kernel_binary, "rosx-x86_64-mmu");
        assert_eq!(twin.user_dir_name, "rosx-user");
        assert_eq!(
            twin.kernel_elf("release"),
            workspace_root()
                .join("target")
                .join("rosx-mmu")
                .join("release")
                .join("rosx-x86_64-mmu")
        );
    }

    #[test]
    fn boot_disk_path_follows_the_kernel_dir_name_rule_under_target() {
        assert_eq!(
            boot_disk_path(x86_64()),
            workspace_root().join("target").join("rosx-boot-disk.img")
        );
        let twin = find("x86_64-mmu").expect("x86_64-mmu is a registered arch");
        assert_eq!(
            boot_disk_path(twin),
            workspace_root().join("target").join("rosx-mmu-boot-disk.img")
        );
        assert_eq!(
            boot_disk_path(x86_32()),
            workspace_root()
                .join("target")
                .join("rosx-i486-boot-disk.img")
        );
    }

    #[test]
    fn find_selects_each_registered_arch_by_name_and_rejects_unknown_names() {
        assert_eq!(find("x86_64").map(|spec| spec.name), Some("x86_64"));
        assert_eq!(
            find("x86_64-mmu").map(|spec| spec.name),
            Some("x86_64-mmu")
        );
        assert_eq!(find("x86_32").map(|spec| spec.name), Some("x86_32"));
        assert_eq!(find("m68k").map(|spec| spec.name), None);
        assert_eq!(find("").map(|spec| spec.name), None);
    }

    #[test]
    fn all_specs_covers_every_registered_runner() {
        let registered: Vec<&str> =
            runner_registry::all().iter().map(|runner| runner.facts().name).collect();
        let covered: Vec<&str> = all_specs().iter().map(|spec| spec.name).collect();
        assert_eq!(covered, registered);
        for name in &registered {
            assert!(find(name).is_some());
        }
    }

    #[test]
    fn all_specs_names_and_order_are_pinned() {
        let names: Vec<&str> = all_specs().iter().map(|spec| spec.name).collect();
        assert_eq!(
            names,
            ["x86_64", "x86_64-mmu", "x86_32", "riscv64", "riscv32", "psx"]
        );
    }

    #[test]
    fn psx_spec_carries_the_rom_and_disc_rosters_and_not_uartd() {
        let psx = find("psx").expect("psx is a registered arch");
        assert_eq!(psx.rom_apps, system::boot_disk::PSX_ROM_APPS);
        assert_eq!(psx.disc_apps, system::boot_disk::PSX_APPS);
        assert!(psx.rom_apps.contains(&"sio1d"));
        assert!(psx.disc_apps.contains(&"sio1d"));
        assert!(!psx.rom_apps.contains(&"uartd"));
        assert!(!psx.disc_apps.contains(&"uartd"));
    }
}
