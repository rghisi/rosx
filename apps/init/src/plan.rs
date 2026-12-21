use alloc::vec::Vec;

pub const MAX_CONF_BYTES: usize = 4096;

const ROM_SOURCE_PREFIX: &str = "rom:";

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
        "service" => {
            let name = parse_program_name(&mut tokens)?;
            let probe = tokens.next().ok_or(PlanError::Malformed)?;
            let rest = tokens.count();
            if probe.is_empty() || rest != 0 {
                return Err(PlanError::Malformed);
            }
            Ok(Step::Service { name, probe })
        }
        "run" => {
            let (name, arguments) = parse_name_and_arguments(&mut tokens)?;
            Ok(Step::Run { name, arguments })
        }
        "handoff" => {
            let (name, arguments) = parse_name_and_arguments(&mut tokens)?;
            Ok(Step::Handoff { name, arguments })
        }
        "conf" => {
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
        "mkdir" => {
            let path = tokens.next().ok_or(PlanError::Malformed)?;
            let rest = tokens.count();
            if !matches!(parse_program(path), Some(Program::Vfs(_))) || rest != 0 {
                return Err(PlanError::Malformed);
            }
            Ok(Step::Mkdir { path })
        }
        "copy" => {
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
