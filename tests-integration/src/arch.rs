use std::env;

use runner_core::PlatformRunner;

const DEFAULT_ARCH: &str = "x86_64";

pub fn current() -> &'static dyn PlatformRunner {
    from_selection(env::var("ROSX_ARCH").ok().as_deref())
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
    use super::from_selection;
    use super::registry_names;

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
        assert_eq!(from_selection(Some("x86_32")).facts().name, "x86_32");
    }

    #[test]
    #[should_panic(
        expected = "ROSX_ARCH is set to 'mips'; valid values are: x86_64, x86_32, riscv64"
    )]
    fn unknown_selection_panics_with_the_full_valid_values_text() {
        from_selection(Some("mips"));
    }

    #[test]
    fn the_valid_values_text_is_the_registry_names_in_order() {
        assert_eq!(registry_names(), "x86_64, x86_32, riscv64");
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

        let x86_32 = from_selection(Some("x86_32")).facts();
        assert_eq!(x86_32.name, "x86_32");
        assert_eq!(x86_32.kernel_manifest, "arch/x86/x86_32/Cargo.toml");
        assert_eq!(x86_32.kernel_target_spec, "arch/x86/x86_32/rosx-i486.json");
        assert_eq!(x86_32.kernel_dir_name, "rosx-i486");
        assert_eq!(x86_32.kernel_binary, "rosx-x86_32");
        assert_eq!(x86_32.user_dir_name, "rosx-i486-user");
    }
}
