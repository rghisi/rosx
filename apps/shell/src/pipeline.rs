use crate::command::Command;
use alloc::string::ToString;
use alloc::vec::Vec;

pub struct Pipeline {
    pub stages: Vec<Command>,
    pub background: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PipelineError {
    EmptyStage,
    MarkerArgument,
}

pub fn parse(line: &str) -> Result<Pipeline, PipelineError> {
    let mut tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.is_empty() {
        return Ok(Pipeline {
            stages: Vec::new(),
            background: false,
        });
    }
    for token in &tokens {
        if token.starts_with('\u{1}') {
            return Err(PipelineError::MarkerArgument);
        }
    }
    let background = tokens.len() > 1 && tokens.last() == Some(&"&");
    if background {
        tokens.pop();
    }
    let mut stages: Vec<Command> = Vec::new();
    let mut stage: Vec<&str> = Vec::new();
    for token in tokens {
        if token == "|" {
            if stage.is_empty() {
                return Err(PipelineError::EmptyStage);
            }
            stages.push(command_from(&stage));
            stage.clear();
        } else {
            stage.push(token);
        }
    }
    if stage.is_empty() {
        return Err(PipelineError::EmptyStage);
    }
    stages.push(command_from(&stage));
    Ok(Pipeline { stages, background })
}

fn command_from(tokens: &[&str]) -> Command {
    Command {
        name: tokens[0].to_string(),
        args: tokens[1..].iter().map(|arg| arg.to_string()).collect(),
        background: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(pipeline: &Pipeline) -> Vec<&str> {
        pipeline.stages.iter().map(|stage| stage.name.as_str()).collect()
    }

    #[test]
    fn an_empty_line_is_an_empty_pipeline() {
        let pipeline = parse("").unwrap();
        assert!(pipeline.stages.is_empty());
        assert!(!pipeline.background);
    }

    #[test]
    fn a_single_word_is_a_one_stage_pipeline() {
        let pipeline = parse("ls").unwrap();
        assert_eq!(names(&pipeline), vec!["ls"]);
        assert!(!pipeline.background);
    }

    #[test]
    fn a_pipe_split_stages_keep_their_arguments() {
        let pipeline = parse("cat a b | wc -l").unwrap();
        assert_eq!(names(&pipeline), vec!["cat", "wc"]);
        assert_eq!(pipeline.stages[0].args, vec!["a", "b"]);
        assert_eq!(pipeline.stages[1].args, vec!["-l"]);
    }

    #[test]
    fn a_glued_pipe_is_an_ordinary_token_not_a_separator() {
        let pipeline = parse("a|b").unwrap();
        assert_eq!(names(&pipeline), vec!["a|b"]);
    }

    #[test]
    fn three_stages_split_on_every_separator() {
        let pipeline = parse("a | b | c").unwrap();
        assert_eq!(names(&pipeline), vec!["a", "b", "c"]);
    }

    #[test]
    fn extra_whitespace_around_separators_changes_nothing() {
        let pipeline = parse("a   |   b").unwrap();
        assert_eq!(names(&pipeline), vec!["a", "b"]);
    }

    #[test]
    fn a_leading_separator_is_an_empty_stage() {
        assert!(matches!(parse("| a"), Err(PipelineError::EmptyStage)));
        assert!(matches!(parse("|"), Err(PipelineError::EmptyStage)));
    }

    #[test]
    fn a_trailing_separator_is_an_empty_stage() {
        assert!(matches!(parse("a |"), Err(PipelineError::EmptyStage)));
        assert!(matches!(parse("a | &"), Err(PipelineError::EmptyStage)));
    }

    #[test]
    fn a_doubled_separator_is_an_empty_stage() {
        assert!(matches!(parse("a | | b"), Err(PipelineError::EmptyStage)));
    }

    #[test]
    fn a_trailing_ampersand_backgrounds_the_whole_pipeline() {
        let pipeline = parse("a | b &").unwrap();
        assert_eq!(names(&pipeline), vec!["a", "b"]);
        assert!(pipeline.background);
    }

    #[test]
    fn a_single_stage_with_ampersand_is_background() {
        let pipeline = parse("pi &").unwrap();
        assert_eq!(names(&pipeline), vec!["pi"]);
        assert!(pipeline.background);
    }

    #[test]
    fn a_bare_ampersand_is_a_stage_name() {
        let pipeline = parse("&").unwrap();
        assert_eq!(names(&pipeline), vec!["&"]);
        assert!(!pipeline.background);
    }

    #[test]
    fn an_ampersand_before_the_end_is_an_ordinary_argument() {
        let pipeline = parse("a | b & 10").unwrap();
        assert!(!pipeline.background);
        assert_eq!(pipeline.stages[1].args, vec!["&", "10"]);
    }

    #[test]
    fn a_reserved_marker_argument_is_refused() {
        assert!(matches!(
            parse("a \u{1}stdio=in:00000101 | b"),
            Err(PipelineError::MarkerArgument)
        ));
        assert!(matches!(
            parse("\u{1}stdio=out:00000101"),
            Err(PipelineError::MarkerArgument)
        ));
        assert!(matches!(
            parse("a | \u{1}stdio=in:00000101"),
            Err(PipelineError::MarkerArgument)
        ));
    }
}
