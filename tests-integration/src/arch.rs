use std::env;

use runner_core::Capability;
use runner_core::PlatformRunner;

const DEFAULT_ARCH: &str = "x86_64";

pub fn current() -> &'static dyn PlatformRunner {
    from_selection(env::var("ROSX_ARCH").ok().as_deref())
}

pub fn requires(capability: Capability, case: &str) -> bool {
    requires_via(current(), capability, case)
}

pub fn requires_ne2k(case: &str) -> bool {
    requires(Capability::Ne2k, case)
}

pub fn requires_ata(case: &str) -> bool {
    requires(Capability::Ata, case)
}

pub fn requires_roster_app(app: &str, case: &str) -> bool {
    let name = current().facts().name;
    if roster_has(name, app) {
        return true;
    }
    eprintln!("skip {case}: {app} is not in the {name} app roster");
    false
}

fn roster_has(arch: &str, app: &str) -> bool {
    match arch {
        "psx" => system::boot_disk::PSX_APPS.contains(&app),
        "riscv64" | "riscv32" => system::boot_disk::RISCV64_APPS.contains(&app),
        _ => system::boot_disk::APP_DIRECTORIES
            .iter()
            .any(|(name, _)| *name == app),
    }
}

fn requires_via(
    arch: &'static dyn PlatformRunner,
    capability: Capability,
    case: &str,
) -> bool {
    if arch.supports(capability) {
        return true;
    }
    eprintln!(
        "skip {case}: {} does not provide the {capability:?} capability",
        arch.facts().name
    );
    false
}

pub fn requires_boot_disk(case: &str) -> bool {
    requires_boot_disk_via(current(), case)
}

fn requires_boot_disk_via(arch: &'static dyn PlatformRunner, case: &str) -> bool {
    if arch.flow_support().boot_disk {
        return true;
    }
    eprintln!(
        "skip {case}: {} has no boot disk, so the disk-boot flow does not exist here",
        arch.facts().name
    );
    false
}

fn from_selection(value: Option<&str>) -> &'static dyn PlatformRunner {
    match value {
        None | Some("") => runner_registry::find(DEFAULT_ARCH)
            .expect("the registry knows the default arch"),
        Some(name) => runner_registry::find(name).unwrap_or_else(|| {
            panic!(
                "ROSX_ARCH is set to '{name}'; valid values are: {}",
                registry_names()
            )
        }),
    }
}

fn registry_names() -> String {
    runner_registry::all()
        .iter()
        .map(|runner| runner.facts().name)
        .collect::<Vec<&str>>()
        .join(", ")
}

pub fn not_ported_to_x86_32() -> bool {
    if current().facts().name == "x86_32" {
        eprintln!(
            "skipped on x86_32: not in the ported subset yet (see plans/x86_32-parity-plan.md)"
        );
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::requires_boot_disk_via;
    use super::requires_via;
    use super::{from_selection, registry_names};
    use runner_core::Capability;

    #[test]
    fn unset_selection_defaults_to_x86_64() {
        assert_eq!(from_selection(None).facts().name, "x86_64");
    }

    #[test]
    fn empty_selection_defaults_to_x86_64() {
        assert_eq!(from_selection(Some("")).facts().name, "x86_64");
    }

    #[test]
    fn explicit_arch_names_select_the_matching_platform() {
        assert_eq!(from_selection(Some("x86_64")).facts().name, "x86_64");
        assert_eq!(from_selection(Some("x86_64-mmu")).facts().name, "x86_64-mmu");
        assert_eq!(from_selection(Some("x86_32")).facts().name, "x86_32");
    }

    #[test]
    #[should_panic(
        expected = "ROSX_ARCH is set to 'mips'; valid values are: x86_64, x86_64-mmu, x86_32, riscv64, riscv32, psx"
    )]
    fn unknown_selection_panics_with_the_full_valid_values_text() {
        from_selection(Some("mips"));
    }

    #[test]
    fn the_valid_values_text_is_the_registry_names_in_order() {
        assert_eq!(
            registry_names(),
            "x86_64, x86_64-mmu, x86_32, riscv64, riscv32, psx"
        );
    }

    #[test]
    fn the_roster_membership_answers_per_arch() {
        use super::roster_has;
        assert!(roster_has("psx", "sio1d"));
        assert!(!roster_has("psx", "ipcprobe"));
        assert!(roster_has("riscv64", "uartd"));
        assert!(!roster_has("riscv64", "sio1d"));
        assert!(roster_has("x86_64", "ipcprobe"));
        assert!(roster_has("x86_64", "syncprb"));
        assert!(roster_has("riscv64", "syncprb"));
        assert!(!roster_has("psx", "syncprb"));
        assert!(roster_has("x86_32", "atad"));
    }

    #[test]
    fn the_registry_facts_are_pinned_per_arch() {
        let x86_64 = from_selection(Some("x86_64")).facts();
        assert_eq!(x86_64.name, "x86_64");
        assert_eq!(x86_64.kernel_manifest, "arch/x86/x86_64/Cargo.toml");
        assert_eq!(x86_64.kernel_target_spec, "arch/x86/x86_64/rosx.json");
        assert_eq!(x86_64.kernel_dir_name, "rosx");
        assert_eq!(x86_64.kernel_binary, "rosx");
        assert_eq!(x86_64.user_dir_name, "rosx-user");

        let twin = from_selection(Some("x86_64-mmu")).facts();
        assert_eq!(twin.name, "x86_64-mmu");
        assert_eq!(twin.kernel_manifest, "arch/x86/x86_64-mmu/Cargo.toml");
        assert_eq!(twin.kernel_target_spec, "arch/x86/x86_64-mmu/rosx-mmu.json");
        assert_eq!(twin.kernel_dir_name, "rosx-mmu");
        assert_eq!(twin.kernel_binary, "rosx-x86_64-mmu");
        assert_eq!(twin.user_dir_name, "rosx-user");

        let x86_32 = from_selection(Some("x86_32")).facts();
        assert_eq!(x86_32.name, "x86_32");
        assert_eq!(x86_32.kernel_manifest, "arch/x86/x86_32/Cargo.toml");
        assert_eq!(x86_32.kernel_target_spec, "arch/x86/x86_32/rosx-i486.json");
        assert_eq!(x86_32.kernel_dir_name, "rosx-i486");
        assert_eq!(x86_32.kernel_binary, "rosx-x86_32");
        assert_eq!(x86_32.user_dir_name, "rosx-i486-user");
    }

    #[test]
    fn the_guards_answer_per_platform_and_the_skip_names_the_case() {
        let riscv = from_selection(Some("riscv64"));
        let x86 = from_selection(Some("x86_64"));
        assert!(!requires_via(riscv, Capability::Ne2k, "a_case"));
        assert!(!requires_via(riscv, Capability::Ata, "a_case"));
        assert!(!requires_boot_disk_via(riscv, "a_case"));
        assert!(requires_via(x86, Capability::Ne2k, "a_case"));
        assert!(requires_via(x86, Capability::Ata, "a_case"));
        assert!(requires_boot_disk_via(x86, "a_case"));
    }
}
