use std::time::Duration;

use tests_integration::qemu::QemuSession;

const BOOT_TIMEOUT: Duration = Duration::from_secs(90);
const MMU_MARKER: &str = "[MMU] tables root=";

#[test]
fn the_twin_reports_its_tables_root_and_the_other_ports_skip() {
    if tests_integration::arch::current().facts().name != "x86_64-mmu" {
        eprintln!(
            "skip the_twin_reports_its_tables_root: only x86_64-mmu builds its own tables yet (roadmap step R1)"
        );
        return;
    }
    let session = QemuSession::spawn();
    session.expect_output(MMU_MARKER, BOOT_TIMEOUT);
    session.expect_output("[KERNEL] Starting", BOOT_TIMEOUT);
    let root = tables_root(&session.content_since(0));
    assert!(
        root != 0 && root % 4096 == 0,
        "the tables root must be a non-zero page-aligned physical address, got {root:#x}"
    );
    println!("the twin's tables root is {root:#x}");
}

fn tables_root(report: &str) -> u64 {
    let line = report
        .lines()
        .find(|line| line.contains(MMU_MARKER))
        .unwrap_or_else(|| panic!("no {MMU_MARKER} line in:\n{report}"));
    let value = line
        .rsplit("root=")
        .next()
        .expect("the marker line carries the root");
    u64::from_str_radix(value.trim_start_matches("0x"), 16)
        .unwrap_or_else(|error| panic!("the {MMU_MARKER} root is not hex: {error}, line:\n{line}"))
}
