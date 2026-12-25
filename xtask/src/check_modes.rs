use std::path::Path;
use std::process::Command;

use crate::rust_scan;

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn line_of(source: &str, offset: usize) -> usize {
    source[..offset].matches('\n').count() + 1
}

fn contains_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut cursor = 0usize;
    while cursor < text.len() {
        let Some(found) = text[cursor..].find(word) else {
            return false;
        };
        cursor += found + word.len();
        let before_ok = cursor - word.len() == 0 || !is_ident_byte(bytes[cursor - word.len() - 1]);
        let after_ok = cursor == text.len() || !is_ident_byte(bytes[cursor]);
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

fn invocation_extent(code: &str, start: usize) -> Option<(usize, usize)> {
    let bytes = code.as_bytes();
    let mut cursor = start + 3;
    if code[cursor..].starts_with("_attr") {
        cursor += 5;
    } else if code[cursor..].starts_with('!') {
        cursor += 1;
    }
    while cursor < code.len() && (bytes[cursor] as char).is_whitespace() {
        cursor += 1;
    }
    let open = cursor;
    if !matches!(bytes.get(cursor), Some(b'(') | Some(b'[') | Some(b'{')) {
        return None;
    }
    let mut depth = 0usize;
    while cursor < code.len() {
        match bytes[cursor] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((open + 1, cursor));
                }
            }
            _ => {}
        }
        cursor += 1;
    }
    None
}

fn first_argument_end(code: &str, open: usize, close: usize) -> usize {
    let bytes = code.as_bytes();
    let mut depth = 1usize;
    let mut cursor = open;
    while cursor < close {
        match bytes[cursor] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b',' if depth == 1 => return cursor,
            _ => {}
        }
        cursor += 1;
    }
    close
}

pub fn feature_gate_violations(path: &str, source: &str) -> Vec<String> {
    let scanned = rust_scan::scan(source);
    let code = &scanned.code;
    let bytes = code.as_bytes();
    let mut violations = Vec::new();
    let mut cursor = 0usize;
    while let Some(found) = code[cursor..].find("cfg") {
        let start = cursor + found;
        cursor = start + 3;
        let before_ok = start == 0 || !is_ident_byte(bytes[start - 1]);
        if !before_ok {
            continue;
        }
        let Some((open, close)) = invocation_extent(code, start) else {
            continue;
        };
        let argument_end = first_argument_end(code, open, close);
        if contains_word(&code[open..argument_end], "feature") {
            let name = if code[start..].starts_with("cfg_attr") {
                "cfg_attr"
            } else {
                "cfg"
            };
            violations.push(format!(
                "{path}:{}: the {name} predicate names the feature key; kernel/ holds no cfg(feature (docs/architecture/memory-models.md)",
                line_of(source, start)
            ));
        }
    }
    violations
}

pub fn run(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args(["ls-files", "kernel/src/*.rs"])
        .current_dir(root)
        .output()
        .map_err(|err| format!("cannot run git: {err}"))?;
    if !output.status.success() {
        return Err("git ls-files kernel/src/*.rs failed".to_string());
    }
    let paths: Vec<String> = String::from_utf8_lossy(&output.stdout).lines().map(str::to_string).collect();
    let mut violations = Vec::new();
    for path in paths {
        let Ok(source) = std::fs::read_to_string(root.join(&path)) else {
            continue;
        };
        violations.extend(feature_gate_violations(&path, &source));
    }
    Ok(violations)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn violations(source: &str) -> Vec<String> {
        feature_gate_violations("kernel/src/x.rs", source)
    }

    #[test]
    fn a_plain_feature_gate_fails() {
        let found = violations("#[cfg(feature = \"paged\")]\nfn region() {}\n");
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("kernel/src/x.rs:1"));
        assert!(found[0].contains("the cfg predicate"));
    }

    #[test]
    fn not_any_and_all_wrappers_all_fail() {
        assert_eq!(violations("#[cfg(not(feature = \"paged\"))]\nfn a() {}\n").len(), 1);
        assert_eq!(violations("#[cfg(any(feature = \"paged\", test))]\nfn b() {}\n").len(), 1);
        assert_eq!(violations("#[cfg(all(feature = \"paged\", not(test)))]\nfn c() {}\n").len(), 1);
    }

    #[test]
    fn a_cfg_attr_predicate_gate_fails() {
        let found = violations("#[cfg_attr(feature = \"paged\", derive(Debug))]\nstruct S;\n");
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("the cfg_attr predicate"));
    }

    #[test]
    fn a_cfg_macro_gate_fails() {
        assert_eq!(violations("let x = cfg!(feature = \"paged\");\n").len(), 1);
    }

    #[test]
    fn brace_and_bracket_delimited_gates_fail() {
        assert_eq!(violations("let x = cfg![feature = \"paged\"];\n").len(), 1);
        assert_eq!(violations("let x = cfg!{feature = \"paged\"};\n").len(), 1);
        assert_eq!(violations("#[cfg{feature = \"paged\"}]\nfn a() {}\n").len(), 1);
        assert_eq!(violations("#[cfg[feature = \"paged\"]]\nfn b() {}\n").len(), 1);
        assert_eq!(violations("#[cfg_attr[feature = \"paged\", derive(Debug)]]\nstruct S;\n").len(), 1);
        assert_eq!(violations("#[cfg_attr{feature = \"paged\", derive(Debug)}]\nstruct T;\n").len(), 1);
    }

    #[test]
    fn a_brace_or_bracket_gate_without_the_feature_key_passes() {
        assert!(violations("let x = cfg![not(test)];\n#[cfg{all(not(test), unix)}]\nfn a() {}\n").is_empty());
    }

    #[test]
    fn the_alloc_error_handler_line_passes() {
        let source = "#![cfg_attr(all(not(test), target_os = \"none\"), feature(alloc_error_handler))]\n";
        assert!(violations(source).is_empty());
    }

    #[test]
    fn a_cfg_attr_second_argument_feature_is_not_a_gate() {
        let source = "#[cfg_attr(test, feature(alloc_error_handler))]\nfn a() {}\n";
        assert!(violations(source).is_empty());
    }

    #[test]
    fn test_gates_pass() {
        let source = "#[cfg(test)]\nmod tests {}\n#[cfg(not(test))]\nfn production() {}\n";
        assert!(violations(source).is_empty());
    }

    #[test]
    fn a_feature_mention_in_a_comment_is_not_a_gate() {
        let source = "// #[cfg(feature = \"paged\")] would be a mode\n/// cfg(feature = \"x\")\nfn a() {}\n";
        assert!(violations(source).is_empty());
    }

    #[test]
    fn a_feature_mention_in_a_string_is_not_a_gate() {
        let source = "let s = \"#[cfg(feature = \\\"paged\\\")]\";\n";
        assert!(violations(source).is_empty());
    }

    #[test]
    fn an_identifier_containing_cfg_is_not_a_macro() {
        let source = "fn cfg_gate() {}\nlet cfg_like = 1;\nlet y = my_cfg(feature);\n";
        assert!(violations(source).is_empty());
    }

    #[test]
    fn one_invocation_yields_one_violation() {
        let source = "#[cfg(any(feature = \"a\", feature = \"b\"))]\nfn x() {}\n#[cfg(test)]\nfn y() {}\n";
        assert_eq!(violations(source).len(), 1);
    }

    #[test]
    fn the_violation_names_the_line_of_the_gate() {
        let source = "fn a() {}\n\n#[cfg(feature = \"paged\")]\nfn b() {}\n";
        assert!(violations(source)[0].contains("kernel/src/x.rs:3"));
    }
}
