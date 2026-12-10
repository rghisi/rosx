use std::fs;
use std::path::Path;

const SKILLS_DIR: &str = ".claude/skills";

pub struct Skill {
    pub dir_name: String,
    pub text: String,
}

fn front_matter_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut lines = text.lines();
    if lines.next()? != "---" {
        return None;
    }
    let prefix = format!("{key}:");
    for line in lines {
        if line == "---" {
            return None;
        }
        if let Some(value) = line.strip_prefix(&prefix) {
            return Some(value.trim());
        }
    }
    None
}

fn is_resource(path: &str) -> bool {
    path.starts_with("scripts/") || path.starts_with("references/")
}

fn resource_paths(dir: &str, text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || "_./-<>*".contains(c))) {
        let word = word.trim_end_matches(['.', ',']);
        if word.contains(['<', '>', '*']) {
            continue;
        }
        let full = if let Some(rest) = word.strip_prefix(&format!("{SKILLS_DIR}/")) {
            match rest.split_once('/') {
                Some((_, tail)) if is_resource(tail) => word.to_string(),
                _ => continue,
            }
        } else if is_resource(word) {
            format!("{SKILLS_DIR}/{dir}/{word}")
        } else {
            continue;
        };
        paths.push(full);
    }
    paths
}

fn indexed_names(agents_md: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_section = false;
    for line in agents_md.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            in_section = heading.trim() == "Skills";
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some(rest) = line.strip_prefix("- `")
            && let Some((name, _)) = rest.split_once('`')
        {
            names.push(name.to_string());
        }
    }
    names
}

pub fn check(skills: &[Skill], agents_md: &str, skills_md: &str, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut violations = Vec::new();
    for skill in skills {
        let dir = &skill.dir_name;
        match front_matter_value(&skill.text, "name") {
            Some(name) if name == dir => {}
            Some(name) => violations.push(format!("{dir}: front matter name '{name}' differs from the directory")),
            None => violations.push(format!("{dir}: front matter has no name")),
        }
        if front_matter_value(&skill.text, "description").is_none_or(str::is_empty) {
            violations.push(format!("{dir}: front matter has no description"));
        }
        for full in resource_paths(dir, &skill.text) {
            if !exists(&full) {
                violations.push(format!("{dir}: SKILL.md names {full}, which does not exist"));
            }
        }
    }
    let indexed = indexed_names(agents_md);
    for skill in skills {
        if !indexed.contains(&skill.dir_name) {
            violations.push(format!("AGENTS.md Skills index does not list {}", skill.dir_name));
        }
    }
    for skill in skills {
        if !skills_md.lines().any(|line| line == format!("## `{}`", skill.dir_name)) {
            violations.push(format!("SKILLS.md has no section for {}", skill.dir_name));
        }
    }
    for name in &indexed {
        if !skills.iter().any(|skill| &skill.dir_name == name) {
            violations.push(format!("AGENTS.md Skills index lists {name}, which has no directory"));
        }
    }
    violations
}

pub fn run(root: &Path) -> Result<Vec<String>, String> {
    let dir = root.join(SKILLS_DIR);
    let mut skills = Vec::new();
    let entries = fs::read_dir(&dir).map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        if !entry.path().is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        let skill_file = entry.path().join("SKILL.md");
        let text = fs::read_to_string(&skill_file)
            .map_err(|error| format!("cannot read {}: {error}", skill_file.display()))?;
        skills.push(Skill { dir_name, text });
    }
    skills.sort_by(|a, b| a.dir_name.cmp(&b.dir_name));
    let agents_md = fs::read_to_string(root.join("AGENTS.md")).map_err(|error| format!("cannot read AGENTS.md: {error}"))?;
    let skills_md = fs::read_to_string(root.join("SKILLS.md")).map_err(|error| format!("cannot read SKILLS.md: {error}"))?;
    Ok(check(&skills, &agents_md, &skills_md, &|path| root.join(path).exists()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(dir: &str, body: &str) -> Skill {
        Skill {
            dir_name: dir.to_string(),
            text: format!("---\nname: {dir}\ndescription: Use it.\n---\n{body}"),
        }
    }

    const SKILLS_DOC: &str = "## `alpha`\n";
    const INDEX: &str = "## Skills\n\n- `alpha` — when.\n\n## Next\n";

    #[test]
    fn a_consistent_tree_has_no_violations() {
        let skills = [skill("alpha", "Run `scripts/a.sh` and `.claude/skills/alpha/references/r.md`.")];
        assert!(check(&skills, INDEX, SKILLS_DOC, &|_| true).is_empty());
    }

    #[test]
    fn a_missing_script_is_named() {
        let skills = [skill("alpha", "Run `scripts/a.sh`.")];
        let violations = check(&skills, INDEX, SKILLS_DOC, &|_| false);
        assert_eq!(violations, vec!["alpha: SKILL.md names .claude/skills/alpha/scripts/a.sh, which does not exist".to_string()]);
    }

    #[test]
    fn a_full_path_to_another_skill_is_checked() {
        let skills = [skill("alpha", "Run `.claude/skills/beta/scripts/b.sh`.")];
        let violations = check(&skills, INDEX, SKILLS_DOC, &|_| false);
        assert_eq!(violations, vec!["alpha: SKILL.md names .claude/skills/beta/scripts/b.sh, which does not exist".to_string()]);
    }

    #[test]
    fn placeholders_in_a_path_are_skipped() {
        let skills = [skill("alpha", "Write `references/<name>.md` and `scripts/*.sh`.")];
        assert!(check(&skills, INDEX, SKILLS_DOC, &|_| false).is_empty());
    }

    #[test]
    fn a_wrong_name_or_missing_description_is_reported() {
        let broken = Skill {
            dir_name: "alpha".to_string(),
            text: "---\nname: beta\n---\n".to_string(),
        };
        let violations = check(&[broken], INDEX, SKILLS_DOC, &|_| true);
        assert_eq!(violations.len(), 2);
    }

    #[test]
    fn a_skill_without_a_section_in_skills_md_is_reported() {
        let skills = [skill("alpha", "")];
        let violations = check(&skills, INDEX, "## `other`\n", &|_| true);
        assert_eq!(violations, vec!["SKILLS.md has no section for alpha".to_string()]);
    }

    #[test]
    fn the_index_and_the_directories_must_match() {
        let skills = [skill("alpha", ""), skill("gamma", "")];
        let violations = check(&skills, "## Skills\n- `alpha` — x\n- `delta` — y\n", SKILLS_DOC, &|_| true);
        assert!(violations.contains(&"AGENTS.md Skills index does not list gamma".to_string()));
        assert!(violations.contains(&"AGENTS.md Skills index lists delta, which has no directory".to_string()));
    }
}
