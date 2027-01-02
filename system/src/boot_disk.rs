#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Directory {
    Bin,
    Games,
    Tests,
    Bench,
    Stress,
    Srv,
}

impl Directory {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bin => "bin",
            Self::Games => "games",
            Self::Tests => "tests",
            Self::Bench => "bench",
            Self::Stress => "stress",
            Self::Srv => "srv",
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Bin => "/bin",
            Self::Games => "/games",
            Self::Tests => "/tests",
            Self::Bench => "/bench",
            Self::Stress => "/stress",
            Self::Srv => "/srv",
        }
    }
}

pub const ALL_DIRECTORIES: [Directory; 6] = [
    Directory::Bin,
    Directory::Games,
    Directory::Tests,
    Directory::Bench,
    Directory::Stress,
    Directory::Srv,
];

pub const SEARCH_PATH: [Directory; 5] = [
    Directory::Bin,
    Directory::Tests,
    Directory::Games,
    Directory::Bench,
    Directory::Stress,
];

pub const APP_DIRECTORIES: [(&str, Directory); 58] = [
    ("pi", Directory::Stress),
    ("randomd", Directory::Srv),
    ("echo", Directory::Srv),
    ("bulk", Directory::Tests),
    ("pong", Directory::Srv),
    ("ping", Directory::Tests),
    ("mem", Directory::Bin),
    ("ps", Directory::Bin),
    ("ipc", Directory::Bin),
    ("vfsd", Directory::Srv),
    ("vfs", Directory::Bin),
    ("snake", Directory::Games),
    ("tetris", Directory::Games),
    ("conway", Directory::Games),
    ("threads", Directory::Tests),
    ("syncprb", Directory::Tests),
    ("waitset", Directory::Tests),
    ("inputd", Directory::Srv),
    ("ps2d", Directory::Srv),
    ("uartd", Directory::Srv),
    ("sio1d", Directory::Srv),
    ("stress", Directory::Stress),
    ("bench", Directory::Bench),
    ("fsbench", Directory::Bench),
    ("atad", Directory::Srv),
    ("cdd", Directory::Srv),
    ("blockd", Directory::Srv),
    ("ata", Directory::Bin),
    ("format", Directory::Bin),
    ("mount", Directory::Bin),
    ("attach", Directory::Bin),
    ("rm", Directory::Bin),
    ("cp", Directory::Bin),
    ("mkdir", Directory::Bin),
    ("rmdir", Directory::Bin),
    ("cat", Directory::Bin),
    ("wc", Directory::Bin),
    ("pcid", Directory::Srv),
    ("ne2kd", Directory::Srv),
    ("pci", Directory::Bin),
    ("ne2k", Directory::Bin),
    ("arp", Directory::Bin),
    ("ipd", Directory::Srv),
    ("ip", Directory::Bin),
    ("tcpd", Directory::Srv),
    ("tcp", Directory::Bin),
    ("httpd", Directory::Bin),
    ("evhttpd", Directory::Bin),
    ("poolhttp", Directory::Bin),
    ("leaky", Directory::Tests),
    ("ipcprobe", Directory::Tests),
    ("ted", Directory::Bin),
    ("init", Directory::Bin),
    ("shell", Directory::Bin),
    ("exiter", Directory::Tests),
    ("spinner", Directory::Tests),
    ("mmio", Directory::Tests),
    ("faultprb", Directory::Tests),
];

pub fn directory_of(app: &str) -> Option<Directory> {
    APP_DIRECTORIES
        .iter()
        .find(|(name, _)| *name == app)
        .map(|(_, directory)| *directory)
}

pub const RISCV64_APPS: [&str; 37] = ["mount", "vfsd", "inputd", "uartd", "shell", "init", "pi", "randomd", "echo", "bulk", "pong", "ping", "mem", "ps", "ipc", "vfs", "snake", "tetris", "conway", "threads", "syncprb", "waitset", "stress", "bench", "fsbench", "rm", "cp", "mkdir", "rmdir", "cat", "wc", "leaky", "ipcprobe", "ted", "exiter", "spinner", "mmio"];

pub const PSX_APPS: [&str; 38] = ["mount", "vfsd", "inputd", "sio1d", "cdd", "blockd", "attach", "shell", "init", "pi", "randomd", "echo", "bulk", "pong", "ping", "mem", "ps", "ipc", "vfs", "snake", "tetris", "conway", "threads", "waitset", "stress", "bench", "fsbench", "rm", "cp", "mkdir", "rmdir", "cat", "wc", "leaky", "ted", "exiter", "spinner", "mmio"];

pub const PSX_ROM_APPS: [&str; 9] = ["init", "shell", "vfsd", "inputd", "sio1d", "cdd", "blockd", "attach", "mount"];

#[cfg(test)]
mod tests {
    use super::*;

    fn apps_in(directory: Directory) -> impl Iterator<Item = &'static str> {
        APP_DIRECTORIES
            .iter()
            .filter(move |(_, entry)| *entry == directory)
            .map(|(name, _)| *name)
    }

    #[test]
    fn table_carries_fifty_eight_apps_with_unique_names() {
        assert_eq!(APP_DIRECTORIES.len(), 58);
        for (name, _) in APP_DIRECTORIES {
            assert_eq!(
                APP_DIRECTORIES.iter().filter(|(other, _)| *other == name).count(),
                1,
                "duplicate app in the table: {name}"
            );
        }
    }

    #[test]
    fn directory_names_fit_the_8_3_stem() {
        for directory in ALL_DIRECTORIES {
            assert!(
                !directory.name().is_empty() && directory.name().len() <= 8,
                "directory name exceeds the 8.3 stem: {}",
                directory.name()
            );
        }
    }

    #[test]
    fn directory_names_are_unique() {
        for directory in ALL_DIRECTORIES {
            assert_eq!(
                ALL_DIRECTORIES
                    .iter()
                    .filter(|other| other.name() == directory.name())
                    .count(),
                1
            );
        }
    }

    #[test]
    fn directory_paths_lead_with_the_volume_root() {
        for directory in ALL_DIRECTORIES {
            assert!(
                directory.path() == format!("/{}", directory.name()),
                "directory path must be the name under the root: {}",
                directory.path()
            );
        }
    }

    #[test]
    fn search_path_is_ordered_and_excludes_services() {
        assert_eq!(
            SEARCH_PATH,
            [
                Directory::Bin,
                Directory::Tests,
                Directory::Games,
                Directory::Bench,
                Directory::Stress,
            ]
        );
        assert!(!SEARCH_PATH.contains(&Directory::Srv));
    }

    #[test]
    fn directory_of_answers_every_table_app_and_refuses_strangers() {
        for (name, directory) in APP_DIRECTORIES {
            assert_eq!(directory_of(name), Some(directory), "{name}");
        }
        assert_eq!(directory_of("nosuchapp"), None);
        assert_eq!(directory_of(""), None);
    }

    #[test]
    fn apps_in_partitions_the_whole_table_exactly_once() {
        let total: usize = ALL_DIRECTORIES.iter().map(|d| apps_in(*d).count()).sum();
        assert_eq!(total, APP_DIRECTORIES.len());
    }

    #[test]
    fn bin_taxonomy_is_pinned() {
        assert_eq!(
            apps_in(Directory::Bin).collect::<Vec<&str>>(),
            [
                "mem", "ps", "ipc", "vfs", "ata", "format", "mount", "attach", "rm", "cp",
                "mkdir", "rmdir", "cat", "wc", "pci", "ne2k", "arp", "ip", "tcp", "httpd", "evhttpd",
                "poolhttp", "ted", "init", "shell",
            ]
        );
    }

    #[test]
    fn games_taxonomy_is_pinned() {
        assert_eq!(
            apps_in(Directory::Games).collect::<Vec<&str>>(),
            ["snake", "tetris", "conway"]
        );
    }

    #[test]
    fn tests_directory_taxonomy_is_pinned() {
        assert_eq!(
            apps_in(Directory::Tests).collect::<Vec<&str>>(),
            ["bulk", "ping", "threads", "syncprb", "waitset", "leaky", "ipcprobe", "exiter", "spinner", "mmio", "faultprb"]
        );
    }

    #[test]
    fn bench_taxonomy_is_pinned() {
        assert_eq!(apps_in(Directory::Bench).collect::<Vec<&str>>(), ["bench", "fsbench"]);
    }

    #[test]
    fn stress_taxonomy_is_pinned() {
        assert_eq!(apps_in(Directory::Stress).collect::<Vec<&str>>(), ["pi", "stress"]);
    }

    #[test]
    fn srv_taxonomy_is_pinned() {
        assert_eq!(
            apps_in(Directory::Srv).collect::<Vec<&str>>(),
            [
                "randomd", "echo", "pong", "vfsd", "inputd", "ps2d", "uartd", "sio1d", "atad",
                "cdd", "blockd", "pcid", "ne2kd", "ipd", "tcpd",
            ]
        );
    }

    #[test]
    fn riscv64_roster_carries_thirty_seven_unique_apps() {
        assert_eq!(RISCV64_APPS.len(), 37);
        for name in RISCV64_APPS {
            assert_eq!(
                RISCV64_APPS.iter().filter(|other| **other == name).count(),
                1,
                "duplicate app in the roster: {name}"
            );
        }
    }

    #[test]
    fn riscv64_roster_resolves_every_name_in_the_directory_table() {
        for name in RISCV64_APPS {
            assert!(
                directory_of(name).is_some(),
                "roster app has no directory entry: {name}"
            );
        }
    }

    #[test]
    fn riscv64_roster_carries_uartd_and_mmio() {
        assert!(RISCV64_APPS.contains(&"uartd"));
        assert!(RISCV64_APPS.contains(&"mmio"));
    }

    #[test]
    fn psx_roster_carries_thirty_eight_unique_apps() {
        assert_eq!(PSX_APPS.len(), 38);
        for name in PSX_APPS {
            assert_eq!(
                PSX_APPS.iter().filter(|other| **other == name).count(),
                1,
                "duplicate app in the roster: {name}"
            );
        }
    }

    #[test]
    fn psx_roster_resolves_every_name_in_the_directory_table() {
        for name in PSX_APPS {
            assert!(
                directory_of(name).is_some(),
                "roster app has no directory entry: {name}"
            );
        }
    }

    #[test]
    fn psx_roster_swaps_uartd_for_sio1d() {
        assert!(PSX_APPS.contains(&"sio1d"));
        assert!(!PSX_APPS.contains(&"uartd"));
        assert!(RISCV64_APPS.contains(&"uartd"));
        assert!(!RISCV64_APPS.contains(&"sio1d"));
    }

    #[test]
    fn psx_disc_roster_returns_the_capacity_trims_and_conway() {
        for name in ["snake", "tetris", "stress", "bench", "fsbench", "conway"] {
            assert!(PSX_APPS.contains(&name), "the returned app is missing from the disc roster: {name}");
        }
    }

    #[test]
    fn psx_rom_roster_pins_the_bootstrap_nine() {
        assert_eq!(PSX_ROM_APPS.len(), 9);
        for name in PSX_ROM_APPS {
            assert_eq!(
                PSX_ROM_APPS.iter().filter(|other| **other == name).count(),
                1,
                "duplicate app in the roster: {name}"
            );
            assert!(
                directory_of(name).is_some(),
                "rom roster app has no directory entry: {name}"
            );
            assert!(PSX_APPS.contains(&name), "the rom roster must ride the disc too: {name}");
        }
        for name in ["sio1d", "cdd", "blockd", "attach", "mount"] {
            assert!(PSX_ROM_APPS.contains(&name), "the boot plan needs {name} in the rom");
        }
        assert!(!PSX_ROM_APPS.contains(&"uartd"));
        assert!(!PSX_ROM_APPS.contains(&"ipcprobe"));
        assert!(!PSX_ROM_APPS.contains(&"syncprb"));
        assert!(!PSX_APPS.contains(&"syncprb"));
    }
}
