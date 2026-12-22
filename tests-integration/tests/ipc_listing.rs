use std::time::Duration;
use tests_integration::arch::requires_ne2k;
use tests_integration::qemu::QemuSession;
use tests_integration::shared::{self, SharedSession, start_ipd};

const LIST_TIMEOUT: Duration = Duration::from_secs(30);
const BOOT_BUDGET: Duration = Duration::from_secs(240);

#[test]
fn ipc_listing_cases_share_one_session() {
    let mut group = SharedSession::spawn("ipc_listing");
    group.case("ipc_classes_lists_the_boot_classes", ipc_classes_lists_the_boot_classes);
    group.case("ipc_ls_shows_boot_services_under_their_class_names", ipc_ls_shows_boot_services_under_their_class_names);
    group.case("ipc_ls_of_the_class_whose_last_service_moved_says_so", ipc_ls_of_the_class_whose_last_service_moved_says_so);
    group.case("ipc_ls_of_an_absent_class_says_so", ipc_ls_of_an_absent_class_says_so);
    group.case("ipc_help_lists_its_commands", ipc_help_lists_its_commands);
}

fn run_ipc(session: &mut QemuSession, command: &str, marker: &str) -> String {
    let mark = session.mark();
    session.send_line(command);
    session.expect_output_since(mark, marker, LIST_TIMEOUT);
    session.content_since(mark)
}

fn ipc_classes_lists_the_boot_classes(session: &mut QemuSession) {
    let output = run_ipc(session, "ipc classes", "vfs");
    let classes: &[&str] = if shared::disk_root() {
        &["input", "kstats", "block", "pci", "vfs"]
    } else {
        &["input", "kstats", "vfs"]
    };
    for class in classes {
        assert!(output.contains(class), "missing class {class}: {output}");
    }
}

fn ipc_ls_shows_boot_services_under_their_class_names(session: &mut QemuSession) {
    let marker = if shared::disk_root() {
        "input/ps2keyboard0"
    } else {
        "input/inputd0"
    };
    let input = run_ipc(session, "ipc ls input", marker);
    assert!(input.contains("PATH"), "header missing: {input}");
    assert!(input.contains("input/inputd0"), "inputd missing: {input}");
    if shared::disk_root() {
        assert!(input.contains("input/ps2keyboard0"), "ps2d missing: {input}");
    }

    if shared::disk_root() {
        let block = run_ipc(session, "ipc ls block", "block/blockd0");
        assert!(block.contains("block/blockd0"), "blockd missing: {block}");

        let pci = run_ipc(session, "ipc ls pci", "pci/pcid0");
        assert!(pci.contains("pci/pcid0"), "pcid missing: {pci}");
    }

    let vfs = run_ipc(session, "ipc ls vfs", "vfs/vfsd0");
    assert!(vfs.contains("vfs/vfsd0"), "vfsd missing: {vfs}");

    let kstats = run_ipc(session, "ipc ls kstats", "kernel");
    assert!(kstats.contains("kstats/kstatsd0"), "kstatsd missing: {kstats}");
    assert!(kstats.contains("kernel"), "kstatsd is kernel-hosted: {kstats}");
}

fn ipc_ls_of_the_class_whose_last_service_moved_says_so(session: &mut QemuSession) {
    run_ipc(session, "ipc ls legacy", "no services in class: legacy");
}

fn ipc_ls_of_an_absent_class_says_so(session: &mut QemuSession) {
    run_ipc(session, "ipc ls zzz-nosuch-class", "no services in class: zzz-nosuch-class");
}

fn ipc_help_lists_its_commands(session: &mut QemuSession) {
    let output = run_ipc(session, "ipc help", "examples:");
    for usage in ["ipc classes", "ipc ls", "ipc tree"] {
        assert!(output.contains(usage), "missing usage line {usage}: {output}");
    }
}

#[test]
fn ipc_tree_shows_ipd_linked_to_ne2kd() {
    if !requires_ne2k("ipc_tree_shows_ipd_linked_to_ne2kd") {
        return;
    }
    let mut session = QemuSession::spawn_ne2k_isa("230.0.0.9:19477");
    session.expect_output("rose>", BOOT_BUDGET);
    session.expect_disk_boot();
    start_ipd(&mut session);

    let output = session.run_command(
        "ipc tree",
        |delta| delta.contains("-> ethernet/ne2k0"),
        5,
        LIST_TIMEOUT,
    );
    assert!(output.contains("ip/ip0:"), "the tree must list ipd: {output}");
    assert!(
        output.contains("-> ethernet/ne2k0"),
        "ipd must show its link to ne2kd: {output}"
    );
}
