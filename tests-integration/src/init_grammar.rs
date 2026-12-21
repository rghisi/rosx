#[path = "../../apps/init/src/plan.rs"]
mod plan;

#[cfg(test)]
mod tests {
    use super::plan::{conf_lines, parse_program, parse_step, PlanError, Program, Step, MAX_CONF_BYTES};

    #[test]
    fn the_volume_conf_cap_pins_at_four_kib() {
        assert_eq!(MAX_CONF_BYTES, 4096);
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
            "service rom:ps2d PS2KEYBOARD\r\n",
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
