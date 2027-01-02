use crate::command::Command;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use system::pipe::{END_READER, END_WRITER};
use usrlib::exit::ExitStatus;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Wiring {
    pub stdin: Option<u32>,
    pub stdout: Option<u32>,
}

impl Wiring {
    pub fn console() -> Self {
        Self {
            stdin: None,
            stdout: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Completion {
    StageDone(usize),
    Interrupted,
}

pub trait StageLauncher {
    fn create_link(&mut self) -> Option<u32>;
    fn open_control(&mut self);
    fn start_stage(&mut self, index: usize, wiring: Wiring) -> Option<()>;
    fn kill_stage(&mut self, index: usize);
    fn close_link(&mut self, link: u32, end: u8);
    fn await_completion(&mut self) -> Completion;
    fn stage_status(&mut self, index: usize) -> Option<ExitStatus>;
    fn stage_completed(&mut self, index: usize) -> bool;
}

pub struct ForegroundOutcome {
    pub lines: Vec<String>,
    pub status: Option<ExitStatus>,
}

pub struct PipelineJob {
    pub name: String,
    pub links: Vec<u32>,
    done: Vec<bool>,
    finished: bool,
    count: usize,
}

#[derive(Debug)]
pub enum Reap {
    Quiet,
    Finished { name: String, status: Option<ExitStatus> },
}

pub fn run_foreground(
    stages: &[Command],
    launcher: &mut dyn StageLauncher,
) -> ForegroundOutcome {
    let count = stages.len();
    let Some(links) = create_links(count, launcher) else {
        return ForegroundOutcome {
            lines: vec![String::from("Cannot create pipe")],
            status: None,
        };
    };
    launcher.open_control();
    if !start_all(count, launcher, &links) {
        return ForegroundOutcome {
            lines: Vec::new(),
            status: None,
        };
    }
    let mut done = vec![false; count];
    let mut lines = Vec::new();
    while done.iter().any(|finished| !*finished) {
        match launcher.await_completion() {
            Completion::StageDone(index) => {
                backstop(launcher, &links, index);
                done[index] = true;
            }
            Completion::Interrupted => {
                lines.push(String::from("^C"));
                for index in 0..count {
                    if !done[index] {
                        launcher.kill_stage(index);
                    }
                }
            }
        }
    }
    close_links(launcher, &links);
    let mut status = None;
    for index in 0..count {
        if let Some(stage_status) = launcher.stage_status(index) {
            if index + 1 == count {
                status = Some(stage_status);
            }
            if let Some(line) = report_line(&stages[index].name, stage_status) {
                lines.push(line);
            }
        }
    }
    ForegroundOutcome { lines, status }
}

pub fn start_background(
    stages: &[Command],
    launcher: &mut dyn StageLauncher,
) -> Result<PipelineJob, Vec<String>> {
    let count = stages.len();
    let Some(links) = create_links(count, launcher) else {
        return Err(vec![String::from("Cannot create pipe")]);
    };
    if !start_all(count, launcher, &links) {
        return Err(Vec::new());
    }
    Ok(PipelineJob {
        name: display_name(stages),
        links,
        done: vec![false; count],
        finished: false,
        count,
    })
}

pub fn reap(job: &mut PipelineJob, launcher: &mut dyn StageLauncher) -> Reap {
    for index in 0..job.count {
        if !job.done[index] && launcher.stage_completed(index) {
            job.done[index] = true;
            backstop(launcher, &job.links, index);
        }
    }
    if !job.finished && job.done.iter().all(|done| *done) {
        job.finished = true;
        return Reap::Finished {
            name: job.name.clone(),
            status: launcher.stage_status(job.count - 1),
        };
    }
    Reap::Quiet
}

fn create_links(count: usize, launcher: &mut dyn StageLauncher) -> Option<Vec<u32>> {
    let mut links = Vec::new();
    for _ in 0..count.saturating_sub(1) {
        match launcher.create_link() {
            Some(id) => links.push(id),
            None => {
                close_links(launcher, &links);
                return None;
            }
        }
    }
    Some(links)
}

fn start_all(count: usize, launcher: &mut dyn StageLauncher, links: &[u32]) -> bool {
    let mut started = 0usize;
    for index in 0..count {
        let wiring = Wiring {
            stdin: index
                .checked_sub(1)
                .and_then(|read_from| links.get(read_from).copied()),
            stdout: links.get(index).copied(),
        };
        if launcher.start_stage(index, wiring).is_none() {
            for killed in (0..started).rev() {
                launcher.kill_stage(killed);
            }
            close_links(launcher, &links);
            return false;
        }
        started += 1;
    }
    true
}

fn backstop(launcher: &mut dyn StageLauncher, links: &[u32], index: usize) {
    if index > 0 {
        if let Some(link) = links.get(index - 1) {
            launcher.close_link(*link, END_READER);
        }
    }
    if let Some(link) = links.get(index) {
        launcher.close_link(*link, END_WRITER);
    }
}

fn close_links(launcher: &mut dyn StageLauncher, links: &[u32]) {
    for link in links {
        launcher.close_link(*link, END_READER);
        launcher.close_link(*link, END_WRITER);
    }
}

fn report_line(name: &str, status: ExitStatus) -> Option<String> {
    match status {
        ExitStatus::Clean(0) | ExitStatus::Interrupted => None,
        ExitStatus::Clean(code) => Some(format!("{} exited with code {}", name, code)),
        ExitStatus::Panicked => Some(format!("{} panicked", name)),
        ExitStatus::Faulted => Some(format!("{} faulted", name)),
        ExitStatus::Unknown { reason, code } => Some(format!(
            "{} exited with reason {} code {}",
            name, reason, code
        )),
    }
}

fn display_name(stages: &[Command]) -> String {
    stages
        .iter()
        .map(|stage| stage.name.as_str())
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    struct Fake {
        create_fails_at: Option<usize>,
        start_fails_at: Option<usize>,
        creates: usize,
        starts: Vec<(usize, Wiring)>,
        kills: Vec<usize>,
        closes: Vec<(u32, u8)>,
        completions: Vec<Completion>,
        statuses: Vec<Option<ExitStatus>>,
        completed: Vec<bool>,
        opens: usize,
        events: Vec<&'static str>,
    }

    impl Fake {
        fn new(_stages: usize, statuses: Vec<Option<ExitStatus>>) -> Self {
            Self {
                create_fails_at: None,
                start_fails_at: None,
                creates: 0,
                starts: Vec::new(),
                kills: Vec::new(),
                closes: Vec::new(),
                completions: Vec::new(),
                statuses,
                completed: Vec::new(),
                opens: 0,
                events: Vec::new(),
            }
        }

        fn queue(&mut self, completions: Vec<Completion>) {
            self.completions = completions;
        }
    }

    impl StageLauncher for Fake {
        fn create_link(&mut self) -> Option<u32> {
            self.events.push("create_link");
            if self.create_fails_at == Some(self.creates) {
                return None;
            }
            let id = 0x100 + self.creates as u32;
            self.creates += 1;
            Some(id)
        }

        fn open_control(&mut self) {
            self.events.push("open_control");
            self.opens += 1;
        }

        fn start_stage(&mut self, index: usize, wiring: Wiring) -> Option<()> {
            self.events.push("start_stage");
            if self.start_fails_at == Some(index) {
                return None;
            }
            self.starts.push((index, wiring));
            Some(())
        }

        fn kill_stage(&mut self, index: usize) {
            self.kills.push(index);
        }

        fn close_link(&mut self, link: u32, end: u8) {
            self.closes.push((link, end));
        }

        fn await_completion(&mut self) -> Completion {
            if self.completions.is_empty() {
                Completion::StageDone(0)
            } else {
                self.completions.remove(0)
            }
        }

        fn stage_status(&mut self, index: usize) -> Option<ExitStatus> {
            self.statuses.get(index).copied().flatten()
        }

        fn stage_completed(&mut self, index: usize) -> bool {
            self.completed.get(index).copied().unwrap_or(false)
        }
    }

    fn stage(name: &str) -> Command {
        Command {
            name: name.to_string(),
            args: Vec::new(),
            background: false,
        }
    }

    fn stages(names: &[&str]) -> Vec<Command> {
        names.iter().map(|name| stage(name)).collect()
    }

    #[test]
    fn every_stage_gets_its_two_neighbouring_links() {
        let mut fake = Fake::new(3, vec![Some(ExitStatus::Clean(0)); 3]);
        fake.queue(vec![
            Completion::StageDone(0),
            Completion::StageDone(1),
            Completion::StageDone(2),
        ]);
        let outcome = run_foreground(&stages(&["a", "b", "c"]), &mut fake);
        assert_eq!(
            fake.starts,
            vec![
                (0, Wiring { stdin: None, stdout: Some(0x100) }),
                (1, Wiring { stdin: Some(0x100), stdout: Some(0x101) }),
                (2, Wiring { stdin: Some(0x101), stdout: None }),
            ]
        );
        assert!(outcome.lines.is_empty());
        assert_eq!(outcome.status, Some(ExitStatus::Clean(0)));
    }

    #[test]
    fn a_launch_failure_kills_started_stages_in_reverse_and_closes_every_link() {
        let mut fake = Fake::new(3, vec![Some(ExitStatus::Clean(0)); 3]);
        fake.start_fails_at = Some(2);
        let outcome = run_foreground(&stages(&["a", "b", "c"]), &mut fake);
        assert_eq!(fake.starts.len(), 2);
        assert_eq!(fake.kills, vec![1, 0]);
        assert_eq!(
            fake.closes,
            vec![
                (0x100, END_READER),
                (0x100, END_WRITER),
                (0x101, END_READER),
                (0x101, END_WRITER),
            ]
        );
        assert!(outcome.lines.is_empty());
        assert_eq!(outcome.status, None);
    }

    #[test]
    fn a_link_failure_closes_the_links_already_created_and_starts_nothing() {
        let mut fake = Fake::new(3, vec![Some(ExitStatus::Clean(0)); 3]);
        fake.create_fails_at = Some(1);
        let outcome = run_foreground(&stages(&["a", "b", "c"]), &mut fake);
        assert!(fake.starts.is_empty());
        assert_eq!(fake.closes, vec![(0x100, END_READER), (0x100, END_WRITER)]);
        assert_eq!(outcome.lines, vec![String::from("Cannot create pipe")]);
    }

    #[test]
    fn each_completed_stage_backstops_its_own_two_ends() {
        let mut fake = Fake::new(3, vec![Some(ExitStatus::Clean(0)); 3]);
        fake.queue(vec![
            Completion::StageDone(0),
            Completion::StageDone(1),
            Completion::StageDone(2),
        ]);
        run_foreground(&stages(&["a", "b", "c"]), &mut fake);
        let backstop_closes: Vec<(u32, u8)> = vec![
            (0x100, END_WRITER),
            (0x100, END_READER),
            (0x101, END_WRITER),
            (0x101, END_READER),
        ];
        assert_eq!(fake.closes[..4], backstop_closes);
        assert_eq!(
            fake.closes[4..],
            vec![
                (0x100, END_READER),
                (0x100, END_WRITER),
                (0x101, END_READER),
                (0x101, END_WRITER),
            ]
        );
    }

    #[test]
    fn an_interrupt_kills_every_stage_still_running_and_reports_once() {
        let mut fake = Fake::new(2, vec![Some(ExitStatus::Interrupted); 2]);
        fake.queue(vec![
            Completion::Interrupted,
            Completion::StageDone(1),
            Completion::StageDone(0),
        ]);
        let outcome = run_foreground(&stages(&["a", "b"]), &mut fake);
        assert_eq!(fake.kills, vec![0, 1]);
        assert_eq!(outcome.lines, vec![String::from("^C")]);
        assert_eq!(outcome.status, Some(ExitStatus::Interrupted));
    }

    #[test]
    fn the_pipeline_status_is_the_last_stages_and_every_abnormal_stage_is_reported() {
        let mut fake = Fake::new(
            3,
            vec![
                Some(ExitStatus::Panicked),
                Some(ExitStatus::Clean(0)),
                Some(ExitStatus::Clean(4)),
            ],
        );
        fake.queue(vec![
            Completion::StageDone(0),
            Completion::StageDone(1),
            Completion::StageDone(2),
        ]);
        let outcome = run_foreground(&stages(&["a", "b", "c"]), &mut fake);
        assert_eq!(
            outcome.lines,
            vec![
                String::from("a panicked"),
                String::from("c exited with code 4"),
            ]
        );
        assert_eq!(outcome.status, Some(ExitStatus::Clean(4)));
    }

    #[test]
    fn an_unknown_status_is_reported_with_its_fields() {
        let mut fake = Fake::new(
            1,
            vec![Some(ExitStatus::Unknown { reason: 4, code: 5 })],
        );
        fake.queue(vec![Completion::StageDone(0)]);
        let outcome = run_foreground(&stages(&["a"]), &mut fake);
        assert_eq!(
            outcome.lines,
            vec![String::from("a exited with reason 4 code 5")]
        );
    }

    #[test]
    fn a_faulted_status_is_reported_by_the_shell() {
        assert_eq!(
            report_line("faultprb", ExitStatus::Faulted),
            Some(String::from("faultprb faulted"))
        );
    }

    #[test]
    fn a_background_job_reaps_each_stage_once_and_finishes_with_the_last_status() {
        let mut fake = Fake::new(2, vec![Some(ExitStatus::Clean(0)); 2]);
        let mut job = start_background(&stages(&["a", "b"]), &mut fake).unwrap();
        assert_eq!(job.name, String::from("a | b"));
        fake.completed = vec![true, false];
        assert!(matches!(reap(&mut job, &mut fake), Reap::Quiet));
        assert_eq!(fake.closes, vec![(0x100, END_WRITER)]);
        fake.completed = vec![true, true];
        match reap(&mut job, &mut fake) {
            Reap::Finished { name, status } => {
                assert_eq!(name, String::from("a | b"));
                assert_eq!(status, Some(ExitStatus::Clean(0)));
            }
            other => panic!("expected Finished, got {other:?}"),
        }
        assert_eq!(
            fake.closes,
            vec![(0x100, END_WRITER), (0x100, END_READER)],
            "each completed stage backstops its own ends exactly once"
        );
        assert!(matches!(reap(&mut job, &mut fake), Reap::Quiet));
        assert_eq!(fake.closes.len(), 2, "a finished job reaps nothing more");
    }

    #[test]
    fn a_background_link_failure_reports_and_closes_nothing() {
        let mut fake = Fake::new(2, vec![Some(ExitStatus::Clean(0)); 2]);
        fake.create_fails_at = Some(0);
        match start_background(&stages(&["a", "b"]), &mut fake) {
            Err(lines) => assert_eq!(lines, vec![String::from("Cannot create pipe")]),
            Ok(_) => panic!("expected the link failure to be reported"),
        }
        assert!(fake.closes.is_empty());
    }

    #[test]
    fn the_control_watcher_opens_before_the_first_stage_starts() {
        let mut fake = Fake::new(2, vec![Some(ExitStatus::Clean(0)); 2]);
        fake.queue(vec![Completion::StageDone(0), Completion::StageDone(1)]);
        run_foreground(&stages(&["a", "b"]), &mut fake);
        let opened = fake
            .events
            .iter()
            .position(|event| *event == "open_control")
            .expect("the foreground run opens the control watcher");
        let first_start = fake
            .events
            .iter()
            .position(|event| *event == "start_stage")
            .expect("the foreground run starts a stage");
        assert!(
            opened < first_start,
            "a ^C arriving before the first stage starts must still reach the watcher, got {:?}",
            fake.events
        );
        assert_eq!(fake.opens, 1);
    }

    #[test]
    fn a_background_run_never_opens_the_control_watcher() {
        let mut fake = Fake::new(2, vec![Some(ExitStatus::Clean(0)); 2]);
        start_background(&stages(&["a", "b"]), &mut fake).unwrap();
        assert_eq!(fake.opens, 0, "background jobs have no foreground control watcher");
    }
}
