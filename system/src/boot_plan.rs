use alloc::string::String;
use alloc::vec::Vec;
use crate::args::{MAX_ARGUMENT_BYTES, MAX_ARGUMENT_COUNT};

pub const VERB_SERVICE: &str = "service";
pub const VERB_RUN: &str = "run";
pub const VERB_HANDOFF: &str = "handoff";
pub const VERB_CONF: &str = "conf";
pub const VERB_MKDIR: &str = "mkdir";
pub const VERB_COPY: &str = "copy";

pub const INIT_ARGV0: &str = "init";

pub const MAX_PLAN_STEPS: usize = MAX_ARGUMENT_COUNT - 1;
pub const MAX_PLAN_BYTES: usize = MAX_ARGUMENT_BYTES;
pub const MAX_CONF_BYTES: usize = 4096;

pub const ROM_SOURCE_PREFIX: &str = "rom:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program<'a> {
    Rom(&'a str),
    Vfs(&'a str),
    ImplicitRom(&'a str),
}

impl<'a> Program<'a> {
    pub fn name(&self) -> &'a str {
        match self {
            Program::Rom(name) | Program::ImplicitRom(name) => name,
            Program::Vfs(path) => path.rsplit_once('/').map_or(*path, |(_, name)| name),
        }
    }
}

pub fn parse_program(token: &str) -> Option<Program<'_>> {
    if token.is_empty() {
        return None;
    }
    if let Some(name) = token.strip_prefix(ROM_SOURCE_PREFIX) {
        if name.is_empty() || name.contains('/') || name.contains(':') {
            return None;
        }
        return Some(Program::Rom(name));
    }
    if let Some(path) = token.strip_prefix('/') {
        if path.is_empty() {
            return None;
        }
        return Some(Program::Vfs(token));
    }
    if token.contains('/') || token.contains(':') {
        return None;
    }
    Some(Program::ImplicitRom(token))
}

#[derive(Debug, Default)]
pub struct BootPlan {
    steps: Vec<String>,
}

impl BootPlan {
    pub fn new() -> BootPlan {
        BootPlan::default()
    }

    pub fn service(mut self, name: &str, probe: &str) -> BootPlan {
        self.add_step(&[VERB_SERVICE, name, probe]);
        self
    }

    pub fn run(mut self, name: &str, arguments: &[&str]) -> BootPlan {
        self.add_step_with_arguments(VERB_RUN, name, arguments);
        self
    }

    pub fn handoff(mut self, name: &str, arguments: &[&str]) -> BootPlan {
        self.add_step_with_arguments(VERB_HANDOFF, name, arguments);
        self
    }

    pub fn conf(mut self, path: &str) -> BootPlan {
        self.add_step(&[VERB_CONF, path]);
        self
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut blob = Vec::new();
        blob.extend_from_slice(INIT_ARGV0.as_bytes());
        blob.push(0);
        for step in &self.steps {
            blob.extend_from_slice(step.as_bytes());
            blob.push(0);
        }
        assert!(
            blob.len() <= MAX_PLAN_BYTES,
            "boot plan exceeds {MAX_PLAN_BYTES} bytes: {}",
            blob.len()
        );
        blob
    }

    fn add_step_with_arguments(&mut self, verb: &str, name: &str, arguments: &[&str]) {
        let mut tokens: Vec<&str> = Vec::with_capacity(arguments.len() + 2);
        tokens.push(verb);
        tokens.push(name);
        tokens.extend_from_slice(arguments);
        self.add_step(&tokens);
    }

    fn add_step(&mut self, tokens: &[&str]) {
        assert!(
            tokens.len() >= 2,
            "a boot plan step needs a verb and an executable name"
        );
        for token in tokens {
            assert!(!token.is_empty(), "a boot plan token must not be empty");
            assert!(
                !token.contains(' '),
                "a boot plan token must not contain spaces: {token}"
            );
        }
        let name = tokens[1];
        assert!(
            parse_program(name).is_some(),
            "a boot plan program must name a source: rom:<name>, /<path>, or a bare name: {name}"
        );
        assert!(
            self.steps.len() < MAX_PLAN_STEPS,
            "a boot plan must not exceed {MAX_PLAN_STEPS} steps"
        );
        self.steps.push(tokens.join(" "));
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step<'a> {
    Service { name: &'a str, probe: &'a str },
    Run { name: &'a str, arguments: Vec<&'a str> },
    Handoff { name: &'a str, arguments: Vec<&'a str> },
    Conf { path: &'a str },
    Mkdir { path: &'a str },
    Copy { source: &'a str, destination: &'a str },
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PlanError {
    Empty,
    UnknownVerb,
    Malformed,
}

pub fn parse_step(line: &str) -> Result<Step<'_>, PlanError> {
    if line.is_empty() {
        return Err(PlanError::Empty);
    }
    let mut tokens = line.split(' ');
    let verb = tokens.next().unwrap_or("");
    match verb {
        VERB_SERVICE => {
            let name = parse_program_name(&mut tokens)?;
            let probe = tokens.next().ok_or(PlanError::Malformed)?;
            let rest = tokens.count();
            if probe.is_empty() || rest != 0 {
                return Err(PlanError::Malformed);
            }
            Ok(Step::Service { name, probe })
        }
        VERB_RUN => {
            let (name, arguments) = parse_name_and_arguments(&mut tokens)?;
            Ok(Step::Run { name, arguments })
        }
        VERB_HANDOFF => {
            let (name, arguments) = parse_name_and_arguments(&mut tokens)?;
            Ok(Step::Handoff { name, arguments })
        }
        VERB_CONF => {
            let path = tokens.next().ok_or(PlanError::Malformed)?;
            let rest = tokens.count();
            if !matches!(
                parse_program(path),
                Some(Program::Vfs(_) | Program::Rom(_))
            ) || rest != 0
            {
                return Err(PlanError::Malformed);
            }
            Ok(Step::Conf { path })
        }
        VERB_MKDIR => {
            let path = tokens.next().ok_or(PlanError::Malformed)?;
            let rest = tokens.count();
            if !matches!(parse_program(path), Some(Program::Vfs(_))) || rest != 0 {
                return Err(PlanError::Malformed);
            }
            Ok(Step::Mkdir { path })
        }
        VERB_COPY => {
            let source = tokens.next().ok_or(PlanError::Malformed)?;
            let destination = tokens.next().ok_or(PlanError::Malformed)?;
            let rest = tokens.count();
            if !matches!(parse_program(source), Some(Program::Rom(_)))
                || !matches!(parse_program(destination), Some(Program::Vfs(_)))
                || rest != 0
            {
                return Err(PlanError::Malformed);
            }
            Ok(Step::Copy { source, destination })
        }
        _ => Err(PlanError::UnknownVerb),
    }
}

pub fn conf_lines(text: &str) -> impl Iterator<Item = (usize, &str)> + '_ {
    text.lines().enumerate().filter_map(|(index, line)| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            None
        } else {
            Some((index + 1, trimmed))
        }
    })
}

fn parse_program_name<'a>(
    tokens: &mut core::str::Split<'a, char>,
) -> Result<&'a str, PlanError> {
    let name = tokens.next().ok_or(PlanError::Malformed)?;
    if parse_program(name).is_none() {
        return Err(PlanError::Malformed);
    }
    Ok(name)
}

fn parse_name_and_arguments<'a>(
    tokens: &mut core::str::Split<'a, char>,
) -> Result<(&'a str, Vec<&'a str>), PlanError> {
    let name = parse_program_name(tokens)?;
    let mut arguments: Vec<&'a str> = Vec::new();
    for token in tokens {
        if token.is_empty() {
            return Err(PlanError::Malformed);
        }
        arguments.push(token);
    }
    Ok((name, arguments))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step_lines(blob: &[u8]) -> Vec<&str> {
        core::str::from_utf8(blob)
            .expect("encoded plan is utf8")
            .split('\0')
            .filter(|argument| !argument.is_empty())
            .collect()
    }

    #[test]
    fn encode_leads_with_argv0_and_nul_terminates_every_step() {
        let plan = BootPlan::new().service("vfsd", "vfs").handoff("shell", &[]);
        assert_eq!(plan.encode(), b"init\0service vfsd vfs\0handoff shell\0");
    }

    #[test]
    fn encode_appends_run_and_handoff_arguments_in_order() {
        let plan = BootPlan::new()
            .run("attach", &["ata"])
            .handoff("shell", &["--fast"]);
        assert_eq!(plan.encode(), b"init\0run attach ata\0handoff shell --fast\0");
    }

    #[test]
    fn every_step_kind_survives_the_encode_parse_round_trip() {
        let plan = BootPlan::new()
            .service("vfsd", "vfs")
            .run("mount", &["hdd", "hdd"])
            .run("mkdir", &[])
            .handoff("shell", &[]);
        let blob = plan.encode();
        let arguments = step_lines(&blob);
        assert_eq!(arguments[0], INIT_ARGV0);
        assert_eq!(
            parse_step(arguments[1]),
            Ok(Step::Service { name: "vfsd", probe: "vfs" })
        );
        assert_eq!(
            parse_step(arguments[2]),
            Ok(Step::Run { name: "mount", arguments: vec!["hdd", "hdd"] })
        );
        assert_eq!(
            parse_step(arguments[3]),
            Ok(Step::Run { name: "mkdir", arguments: vec![] })
        );
        assert_eq!(
            parse_step(arguments[4]),
            Ok(Step::Handoff { name: "shell", arguments: vec![] })
        );
    }

    #[test]
    fn a_full_service_roster_fits_the_argument_budget() {
        let plan = BootPlan::new()
            .service("vfsd", "vfs")
            .service("inputd", "input")
            .service("ps2d", "input/ps2keyboard0")
            .service("atad", "ata")
            .service("randomd", "RANDOM")
            .service("echo", "BULKECHO")
            .service("pong", "PING")
            .handoff("shell", &[]);
        let blob = plan.encode();
        assert!(blob.len() <= MAX_PLAN_BYTES);
        assert_eq!(
            blob.iter().filter(|byte| **byte == 0).count(),
            9,
            "one nul per step plus argv0"
        );
    }

    #[test]
    fn the_step_cap_matches_the_argument_count_minus_argv0() {
        assert_eq!(MAX_PLAN_STEPS, MAX_ARGUMENT_COUNT - 1);
    }

    #[test]
    fn a_max_length_plan_encodes_within_the_argument_budget() {
        let mut plan = BootPlan::new();
        for _ in 0..MAX_PLAN_STEPS {
            plan = plan.service("vfsd", "vfs");
        }
        assert_eq!(step_lines(&plan.encode()).len(), MAX_PLAN_STEPS + 1);
    }

    #[test]
    fn the_shipped_plan_encodes_within_the_argument_budget() {
        let plan = BootPlan::new()
            .service("rom:atad", "ata")
            .service("rom:blockd", "block")
            .run("rom:attach", &["ata"])
            .service("rom:vfsd", "vfs")
            .service("rom:inputd", "input")
            .service("rom:ps2d", "input/ps2keyboard0")
            .run("rom:mount", &["ata0d0p0", "/"])
            .conf("/init.cfg")
            .service("/srv/pcid", "pci")
            .service("/srv/ne2kd", "ethernet")
            .handoff("/bin/shell", &[])
            .handoff("rom:shell", &[]);
        let blob = plan.encode();
        assert_eq!(step_lines(&blob).len(), 13, "argv0 plus the twelve shipped steps");
        assert!(blob.len() <= MAX_PLAN_BYTES);
    }

    #[test]
    fn the_conf_builder_round_trips_through_encode_and_parse() {
        let plan = BootPlan::new().conf("/init.cfg").handoff("/bin/shell", &[]);
        let blob = plan.encode();
        let arguments = step_lines(&blob);
        assert_eq!(arguments[0], INIT_ARGV0);
        assert_eq!(parse_step(arguments[1]), Ok(Step::Conf { path: "/init.cfg" }));
        assert_eq!(
            parse_step(arguments[2]),
            Ok(Step::Handoff { name: "/bin/shell", arguments: vec![] })
        );
    }

    #[test]
    #[should_panic(expected = "must not exceed")]
    fn one_step_past_the_cap_panics() {
        let mut plan = BootPlan::new();
        for _ in 0..=MAX_PLAN_STEPS {
            plan = plan.service("a", "b");
        }
    }

    #[test]
    #[should_panic(expected = "must not contain spaces")]
    fn a_space_bearing_token_panics() {
        BootPlan::new().service("two words", "vfs");
    }

    #[test]
    #[should_panic(expected = "must not be empty")]
    fn an_empty_token_panics() {
        BootPlan::new().service("vfsd", "");
    }

    #[test]
    #[should_panic(expected = "exceeds")]
    fn a_plan_past_the_byte_budget_panics() {
        let long_name = alloc::string::String::from_iter(core::iter::repeat('n').take(60));
        let mut plan = BootPlan::new();
        for _ in 0..MAX_PLAN_STEPS {
            plan = plan.service(long_name.as_str(), "vfs");
        }
        let _ = plan.encode();
    }

    #[test]
    fn parse_accepts_a_run_with_no_arguments() {
        assert_eq!(
            parse_step("run mkdir"),
            Ok(Step::Run { name: "mkdir", arguments: vec![] })
        );
    }

    #[test]
    fn parse_rejects_malformed_lines() {
        assert_eq!(parse_step(""), Err(PlanError::Empty));
        assert_eq!(parse_step("start vfsd"), Err(PlanError::UnknownVerb));
        assert_eq!(parse_step("service"), Err(PlanError::Malformed));
        assert_eq!(parse_step("service vfsd"), Err(PlanError::Malformed));
        assert_eq!(parse_step("service vfsd VFS extra"), Err(PlanError::Malformed));
        assert_eq!(parse_step("service vfsd  VFS"), Err(PlanError::Malformed));
        assert_eq!(parse_step("run"), Err(PlanError::Malformed));
        assert_eq!(parse_step("handoff"), Err(PlanError::Malformed));
        assert_eq!(parse_step("run mount "), Err(PlanError::Malformed));
        assert_eq!(parse_step("run mount  hdd"), Err(PlanError::Malformed));
    }

    #[test]
    fn program_source_recognizes_all_three_forms() {
        assert_eq!(parse_program("rom:vfsd"), Some(Program::Rom("vfsd")));
        assert_eq!(parse_program("/shell"), Some(Program::Vfs("/shell")));
        assert_eq!(parse_program("vfsd"), Some(Program::ImplicitRom("vfsd")));
    }

    #[test]
    fn program_name_gives_the_source_stripped_identity() {
        assert_eq!(parse_program("rom:vfsd").unwrap().name(), "vfsd");
        assert_eq!(parse_program("/shell").unwrap().name(), "shell");
        assert_eq!(parse_program("shell").unwrap().name(), "shell");
    }

    #[test]
    fn program_source_refuses_tokens_that_name_no_coherent_source() {
        for token in [
            "", "rom:", "rom:/vfsd", "rom:at/ad", "rom:disk:1", "/", "hdd/shell", "x:y",
        ] {
            assert_eq!(parse_program(token), None, "{token} names no program");
        }
    }

    #[test]
    fn sourced_program_names_survive_the_encode_parse_round_trip() {
        let plan = BootPlan::new()
            .service("rom:vfsd", "vfs")
            .run("rom:mount", &["ata0d0p0", "/"])
            .handoff("/shell", &[]);
        let blob = plan.encode();
        let arguments = step_lines(&blob);
        assert_eq!(
            parse_step(arguments[1]),
            Ok(Step::Service { name: "rom:vfsd", probe: "vfs" })
        );
        assert_eq!(
            parse_step(arguments[2]),
            Ok(Step::Run { name: "rom:mount", arguments: vec!["ata0d0p0", "/"] })
        );
        assert_eq!(
            parse_step(arguments[3]),
            Ok(Step::Handoff { name: "/shell", arguments: vec![] })
        );
    }

    #[test]
    fn bare_names_decode_as_implicit_rom_programs() {
        let Ok(Step::Handoff { name, .. }) = parse_step("handoff shell") else {
            panic!("bare names stay valid implicit-rom steps");
        };
        assert_eq!(parse_program(name), Some(Program::ImplicitRom("shell")));
    }

    #[test]
    fn parse_rejects_a_step_whose_program_token_names_no_source() {
        assert_eq!(parse_step("run /"), Err(PlanError::Malformed));
        assert_eq!(parse_step("service rom: VFS"), Err(PlanError::Malformed));
        assert_eq!(parse_step("handoff a/b"), Err(PlanError::Malformed));
    }

    #[test]
    #[should_panic(expected = "must name a source")]
    fn the_builder_refuses_a_rom_prefix_without_a_name() {
        BootPlan::new().service("rom:", "vfs");
    }

    #[test]
    #[should_panic(expected = "must name a source")]
    fn the_builder_refuses_a_bare_slash_as_a_program() {
        BootPlan::new().handoff("/", &[]);
    }

    #[test]
    fn parse_accepts_a_conf_step_whose_path_names_the_root() {
        assert_eq!(parse_step("conf /init.cfg"), Ok(Step::Conf { path: "/init.cfg" }));
    }

    #[test]
    fn parse_rejects_conf_lines_whose_path_names_no_vfs_file() {
        assert_eq!(parse_step("conf"), Err(PlanError::Malformed));
        assert_eq!(parse_step("conf init.cfg"), Err(PlanError::Malformed));
        assert_eq!(parse_step("conf shell"), Err(PlanError::Malformed));
        assert_eq!(parse_step("conf rom:"), Err(PlanError::Malformed));
        assert_eq!(parse_step("conf /"), Err(PlanError::Malformed));
        assert_eq!(parse_step("conf  /init.cfg"), Err(PlanError::Malformed));
        assert_eq!(parse_step("conf /a.cfg extra"), Err(PlanError::Malformed));
    }

    #[test]
    fn parse_accepts_a_conf_step_whose_source_is_a_rom_entry() {
        assert_eq!(
            parse_step("conf rom:unpack.recipe"),
            Ok(Step::Conf { path: "rom:unpack.recipe" })
        );
    }

    #[test]
    fn parse_accepts_mkdir_of_one_absolute_path() {
        assert_eq!(parse_step("mkdir /bin"), Ok(Step::Mkdir { path: "/bin" }));
    }

    #[test]
    fn parse_rejects_mkdir_without_exactly_one_vfs_path() {
        assert_eq!(parse_step("mkdir"), Err(PlanError::Malformed));
        assert_eq!(parse_step("mkdir bin"), Err(PlanError::Malformed));
        assert_eq!(parse_step("mkdir rom:bin"), Err(PlanError::Malformed));
        assert_eq!(parse_step("mkdir /"), Err(PlanError::Malformed));
        assert_eq!(parse_step("mkdir /a /b"), Err(PlanError::Malformed));
    }

    #[test]
    fn parse_accepts_copy_of_a_rom_entry_to_a_vfs_path() {
        assert_eq!(
            parse_step("copy rom:shell /bin/shell"),
            Ok(Step::Copy { source: "rom:shell", destination: "/bin/shell" })
        );
    }

    #[test]
    fn parse_rejects_copy_without_a_rom_source_and_a_vfs_destination() {
        assert_eq!(parse_step("copy"), Err(PlanError::Malformed));
        assert_eq!(parse_step("copy rom:shell"), Err(PlanError::Malformed));
        assert_eq!(parse_step("copy shell /bin/shell"), Err(PlanError::Malformed));
        assert_eq!(parse_step("copy /bin/shell /bin/other"), Err(PlanError::Malformed));
        assert_eq!(parse_step("copy rom:shell rom:other"), Err(PlanError::Malformed));
        assert_eq!(parse_step("copy rom:shell shell"), Err(PlanError::Malformed));
        assert_eq!(parse_step("copy rom:shell /bin/shell x"), Err(PlanError::Malformed));
    }

    #[test]
    fn a_recipe_of_mkdir_and_copy_lines_parses_with_parse_step() {
        let text = "# generated\nmkdir /bin\nmkdir /srv\n\ncopy rom:shell /bin/shell\ncopy rom:vfsd /srv/vfsd\n";
        let steps: Vec<_> = conf_lines(text).map(|(_, line)| parse_step(line)).collect();
        assert_eq!(steps.len(), 4);
        assert!(steps.iter().all(Result::is_ok));
    }

    #[test]
    fn conf_lines_skips_blank_and_comment_lines_and_numbers_across_them() {
        let text = "# a comment\n\n  \nrun mkdir\r\n\t\nhandoff /bin/shell";
        let lines: Vec<(usize, &str)> = conf_lines(text).collect();
        assert_eq!(lines, vec![(4, "run mkdir"), (6, "handoff /bin/shell")]);
    }

    #[test]
    fn conf_lines_keeps_a_last_line_without_a_newline() {
        let lines: Vec<(usize, &str)> = conf_lines("one\ntwo").collect();
        assert_eq!(lines, vec![(1, "one"), (2, "two")]);
    }

    #[test]
    fn conf_text_lines_of_every_kind_parse_with_parse_step() {
        let text = concat!(
            "# boot additions\n",
            "\n",
            "service rom:ps2d input/ps2keyboard0\r\n",
            "run /bin/mkdir /from-conf\n",
            "handoff /bin/shell\n",
            "conf /more.cfg",
        );
        let mut seen = 0;
        for (number, line) in conf_lines(text) {
            seen += 1;
            assert!(
                matches!(
                    parse_step(line),
                    Ok(Step::Service { .. })
                        | Ok(Step::Run { .. })
                        | Ok(Step::Handoff { .. })
                        | Ok(Step::Conf { .. })
                ),
                "conf line {number} {line:?} must parse"
            );
        }
        assert_eq!(seen, 4);
    }
}
