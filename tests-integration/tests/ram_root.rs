use std::time::Duration;
use tests_integration::fat_disk::{built_elf, create_bootable, tools_available};
use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(120);
const OP_BUDGET: Duration = Duration::from_secs(60);
const DISK_BYTES: usize = 12 * 1024 * 1024;
const RECIPE: &[u8] = b"# test recipe\nmkdir /ramroot/bin\ncopy rom:mkdir /ramroot/bin/mkdir\ncopy rom:absent /ramroot/bin/absent\n";
const INIT_CFG: &[u8] = b"mkdir /ramroot\nrun rom:mount ram /ramroot\nconf rom:unpack.recipe\n";

fn run(session: &mut QemuSession, command: &str) -> String {
    let mark = session.mark();
    session.send_line(command);
    session.expect_output_since(mark, "rose>", OP_BUDGET);
    session.content_since(mark)
}

#[test]
fn init_mounts_a_ram_volume_and_unpacks_the_rom_recipe_into_it() {
    if !tests_integration::arch::requires_boot_disk("init_mounts_a_ram_volume_and_unpacks_the_rom_recipe_into_it") {
        return;
    }
    if !tools_available() {
        eprintln!("skipped: mtools not installed, skipping the ram volume flow");
        return;
    }
    let staging = tempfile::tempdir().expect("tempdir for the boot disk image");
    let disk = create_bootable(staging.path(), "boot-disk.img", DISK_BYTES);
    for directory in ["::/bin", "::/srv"] {
        disk.make_directory(directory);
    }
    disk.copy(&built_elf("shell"), "::/bin/shell");
    disk.write_seed(INIT_CFG, "::/init.cfg");
    let mkdir_elf = std::fs::read(built_elf("mkdir")).expect("read the mkdir ELF");
    disk.install_initrd_with(&[
        ("unpack.recipe", RECIPE),
        ("mkdir", mkdir_elf.as_slice()),
    ]);

    let mut session = QemuSession::spawn_with_master_disk(disk.path());
    session.expect_output("mount ok device=ram dir=/ramroot", BOOT_BUDGET);
    session.expect_output("[VFSD] mounted ram volume at /ramroot", BOOT_BUDGET);
    session.expect_output("[INIT] copy rom:absent not available", BOOT_BUDGET);
    session.expect_output("[INIT] handing over to /bin/shell", BOOT_BUDGET);
    session.expect_output("rose>", BOOT_BUDGET);

    let listing = run(&mut session, "ls /ramroot/bin");
    assert!(
        listing.contains("mkdir") && !listing.contains("absent"),
        "the recipe must have copied the ROM entry and skipped the missing one: {listing}"
    );

    run(&mut session, "/ramroot/bin/mkdir /ramroot/made");
    let listing = run(&mut session, "ls /ramroot");
    assert!(
        listing.contains("made"),
        "a program copied from the ROM must run from the ram volume: {listing}"
    );
}
