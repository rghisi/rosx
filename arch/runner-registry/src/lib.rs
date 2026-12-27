use runner_core::PlatformRunner;

pub use x86_runner::chain;

pub static RUNNERS: [&'static dyn PlatformRunner; 6] = [
    &x86_runner::X86_64,
    &x86_runner::X86_64_MMU,
    &x86_runner::X86_32,
    &riscv_runner::RISCV64,
    &riscv_runner::RISCV32,
    &psx_runner::PSX,
];

pub fn find(name: &str) -> Option<&'static dyn PlatformRunner> {
    RUNNERS
        .into_iter()
        .find(|runner| runner.facts().name == name)
}

pub fn all() -> &'static [&'static dyn PlatformRunner] {
    &RUNNERS
}

#[cfg(test)]
mod tests {
    use super::all;
    use super::find;

    #[test]
    fn find_selects_each_registered_runner_by_name() {
        assert_eq!(
            find("x86_64").map(|runner| runner.facts().name),
            Some("x86_64")
        );
        assert_eq!(
            find("x86_64-mmu").map(|runner| runner.facts().name),
            Some("x86_64-mmu")
        );
        assert_eq!(
            find("x86_32").map(|runner| runner.facts().name),
            Some("x86_32")
        );
        assert_eq!(
            find("riscv64").map(|runner| runner.facts().name),
            Some("riscv64")
        );
        assert_eq!(
            find("riscv32").map(|runner| runner.facts().name),
            Some("riscv32")
        );
        assert_eq!(find("psx").map(|runner| runner.facts().name), Some("psx"));
        assert_eq!(find("m68k").map(|runner| runner.facts().name), None);
        assert_eq!(find("").map(|runner| runner.facts().name), None);
    }

    #[test]
    fn all_lists_every_runner_in_order() {
        let names: Vec<&str> = all().iter().map(|runner| runner.facts().name).collect();
        assert_eq!(
            names,
            vec![
                "x86_64",
                "x86_64-mmu",
                "x86_32",
                "riscv64",
                "riscv32",
                "psx"
            ]
        );
    }
}
