use system::boot_disk::{directory_of, ALL_DIRECTORIES};
use system::boot_plan::{VERB_COPY, VERB_MKDIR};

pub const RECIPE_NAME: &str = "unpack.recipe";

pub fn carries_ramdisk(roster: &[&str], bootstrap: &[&str]) -> bool {
    roster.iter().any(|app| !bootstrap.contains(app))
}

pub fn unpack_recipe(roster: &[&str]) -> String {
    let placed: Vec<(&str, &str)> = roster
        .iter()
        .filter_map(|app| directory_of(app).map(|directory| (*app, directory.path())))
        .collect();
    let mut text = String::new();
    for directory in ALL_DIRECTORIES {
        if placed.iter().any(|(_, path)| *path == directory.path()) {
            text.push_str(&format!("{VERB_MKDIR} {}\n", directory.path()));
        }
    }
    for (app, path) in placed {
        text.push_str(&format!("{VERB_COPY} rom:{app} {path}/{app}\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use system::boot_plan::{conf_lines, parse_step, Step};

    #[test]
    fn the_recipe_creates_each_used_directory_once_before_any_copy() {
        let recipe = unpack_recipe(&["shell", "echo", "ps"]);
        let lines: Vec<&str> = recipe.lines().collect();
        assert_eq!(
            lines,
            vec![
                "mkdir /bin",
                "mkdir /srv",
                "copy rom:shell /bin/shell",
                "copy rom:echo /srv/echo",
                "copy rom:ps /bin/ps",
            ]
        );
    }

    #[test]
    fn an_app_without_a_directory_is_left_out() {
        let recipe = unpack_recipe(&["shell", "stranger"]);
        assert_eq!(recipe, "mkdir /bin\ncopy rom:shell /bin/shell\n");
    }

    #[test]
    fn every_recipe_line_parses_as_a_plan_step() {
        let roster: Vec<&str> = system::boot_disk::APP_DIRECTORIES
            .iter()
            .map(|(name, _)| *name)
            .collect();
        let recipe = unpack_recipe(&roster);
        let mut copies = 0;
        for (number, line) in conf_lines(&recipe) {
            match parse_step(line) {
                Ok(Step::Copy { .. }) => copies += 1,
                Ok(Step::Mkdir { .. }) => {}
                other => panic!("line {number} {line:?} parsed as {other:?}"),
            }
        }
        assert_eq!(copies, roster.len());
    }

    #[test]
    fn only_a_roster_beyond_the_bootstrap_set_carries_a_ramdisk() {
        assert!(!carries_ramdisk(&["shell", "init"], &["shell", "init", "vfsd"]));
        assert!(carries_ramdisk(&["shell", "ps"], &["shell", "init"]));
    }
}
