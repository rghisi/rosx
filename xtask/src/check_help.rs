use std::fs;
use std::path::Path;

use system::boot_disk::APP_DIRECTORIES;

pub struct App {
    pub name: String,
    pub main_rs: Option<String>,
}

pub fn check(apps: &[App]) -> Vec<String> {
    let mut violations = Vec::new();
    for app in apps {
        let Some(text) = &app.main_rs else {
            violations.push(format!(
                "{}: the help rule needs apps/{}/src/main.rs, which is missing",
                app.name, app.name
            ));
            continue;
        };
        if !text.contains("usrlib::help::") {
            violations.push(format!(
                "{}: the help rule needs a usrlib::help:: call in apps/{}/src/main.rs",
                app.name, app.name
            ));
        }
        if !text.contains("Spec") {
            violations.push(format!(
                "{}: the help rule needs a help Spec in apps/{}/src/main.rs",
                app.name, app.name
            ));
        }
        if !text.contains("help::wants_help(") {
            violations.push(format!(
                "{}: the help rule needs a help::wants_help( call in apps/{}/src/main.rs",
                app.name, app.name
            ));
        }
    }
    violations
}

pub fn run(root: &Path) -> Result<Vec<String>, String> {
    let apps: Vec<App> = APP_DIRECTORIES
        .iter()
        .map(|(name, _)| App {
            name: (*name).to_string(),
            main_rs: fs::read_to_string(
                root.join("apps").join(name).join("src").join("main.rs"),
            )
            .ok(),
        })
        .collect();
    Ok(check(&apps))
}

#[cfg(test)]
mod tests {
    use super::{App, check};
    use std::path::Path;

    const WITH_HELP: &str = "use usrlib::help;\nuse usrlib::help::Spec;\nconst SPEC: Spec = Spec { name: \"x\" };\nfn main() { if help::wants_help(&usrlib::args()) { println!(\"{}\"); } }\n";

    #[test]
    fn an_app_with_a_help_spec_passes() {
        let apps = [App {
            name: "good".to_string(),
            main_rs: Some(WITH_HELP.to_string()),
        }];
        assert!(check(&apps).is_empty());
    }

    #[test]
    fn an_app_without_help_is_named_with_the_rule() {
        let apps = [App {
            name: "bare".to_string(),
            main_rs: Some("fn main() {}\n".to_string()),
        }];
        let violations = check(&apps);
        assert_eq!(violations.len(), 3);
        assert!(violations[0].starts_with("bare: the help rule"));
        assert!(violations[0].contains("apps/bare/src/main.rs"));
    }

    #[test]
    fn an_app_that_only_imports_the_spec_is_named() {
        let apps = [App {
            name: "importer".to_string(),
            main_rs: Some("use usrlib::help::Spec;\nconst SPEC: Spec = SPEC_UNUSED;\n".to_string()),
        }];
        let violations = check(&apps);
        assert_eq!(
            violations,
            vec!["importer: the help rule needs a help::wants_help( call in apps/importer/src/main.rs"]
        );
    }

    #[test]
    fn a_missing_main_rs_is_named() {
        let apps = [App {
            name: "ghost".to_string(),
            main_rs: None,
        }];
        assert_eq!(
            check(&apps),
            vec!["ghost: the help rule needs apps/ghost/src/main.rs, which is missing"]
        );
    }

    #[test]
    fn the_real_tree_has_no_violations() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        assert!(super::run(root).unwrap().is_empty());
    }
}
