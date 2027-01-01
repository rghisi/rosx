use std::time::{Duration, Instant};
use tests_integration::qemu::QemuSession;
use tests_integration::shared::SharedSession;

const PROMPT: &str = "rose>";
const COUNT_TIMEOUT: Duration = Duration::from_secs(60);
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(20);
const REPEAT_TIMEOUT: Duration = Duration::from_secs(30);
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(120);
const REPEATS: usize = system::pipe::MAX_PIPES as usize + 4;
const RING_BYTES: u64 = system::pipe::RING_BYTES as u64;

#[test]
fn pipes_cases_share_one_session() {
    let mut group = SharedSession::spawn("pipes");
    group.case("cat_into_wc_matches_wc_on_the_file", cat_into_wc_matches_wc_on_the_file);
    group.case("a_three_stage_pipeline_reaches_eof", a_three_stage_pipeline_reaches_eof);
    group.case(
        "a_pipe_larger_than_the_ring_does_not_stall",
        a_pipe_larger_than_the_ring_does_not_stall,
    );
    group.case("ctrl_c_kills_every_stage", ctrl_c_kills_every_stage);
    group.case("repeated_pipelines_free_their_pipes", repeated_pipelines_free_their_pipes);
    group.case("an_unknown_stage_starts_nothing", an_unknown_stage_starts_nothing);
    group.case("a_built_in_stage_is_refused", a_built_in_stage_is_refused);
    group.case("a_bare_cat_prints_help", a_bare_cat_prints_help);
    group.case(
        "a_background_pipeline_reports_finished_once",
        a_background_pipeline_reports_finished_once,
    );
}

fn counts(content: &str) -> Option<(u64, u64, u64)> {
    content.lines().find_map(|line| {
        let mut tokens = line.split_whitespace();
        let lines = tokens.next()?.parse().ok()?;
        let words = tokens.next()?.parse().ok()?;
        let bytes = tokens.next()?.parse().ok()?;
        Some((lines, words, bytes))
    })
}

fn window_tail(content: &str) -> String {
    let char_count = content.chars().count();
    if char_count <= 2000 {
        return content.to_string();
    }
    content.chars().skip(char_count - 2000).collect()
}

fn cat_into_wc_matches_wc_on_the_file(session: &mut QemuSession) {
    let direct_mark = session.mark();
    session.send_line("wc /bin/shell");
    session.expect_output_since(direct_mark, PROMPT, COUNT_TIMEOUT);
    let direct_window = session.content_since(direct_mark);
    let direct = counts(&direct_window).unwrap_or_else(|| {
        panic!("direct wc must report counts, window tail:\n{}", window_tail(&direct_window))
    });

    let piped_mark = session.mark();
    session.send_line("cat /bin/shell | wc");
    session.expect_output_since(piped_mark, PROMPT, COUNT_TIMEOUT);
    let piped_window = session.content_since(piped_mark);
    let piped = counts(&piped_window).unwrap_or_else(|| {
        panic!("piped wc must report counts, window tail:\n{}", window_tail(&piped_window))
    });

    assert_eq!(
        direct, piped,
        "the pipeline counts must equal the direct-file counts"
    );
}

fn a_three_stage_pipeline_reaches_eof(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("cat /bin/shell | cat | wc");
    session.expect_output_since(mark, PROMPT, COUNT_TIMEOUT);
    let window = session.content_since(mark);
    let observed = counts(&window).unwrap_or_else(|| {
        panic!("the three-stage pipeline must reach eof and report counts, window tail:\n{}", window_tail(&window))
    });
    assert!(observed.2 > 0, "the three-stage pipeline must move bytes, got {observed:?}");
}

fn a_pipe_larger_than_the_ring_does_not_stall(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("cat /bin/shell | wc");
    session.expect_output_since(mark, PROMPT, COUNT_TIMEOUT);
    let window = session.content_since(mark);
    let observed = counts(&window).unwrap_or_else(|| {
        panic!("a file larger than the ring must flow through without stalling, window tail:\n{}", window_tail(&window))
    });
    assert!(
        observed.2 > RING_BYTES,
        "the byte count must exceed the {RING_BYTES}-byte ring, got {observed:?}"
    );
}

fn ctrl_c_kills_every_stage(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("cat /bin/shell | spinner");
    session.expect_output_since(mark, "spinner ready", COUNT_TIMEOUT);
    session.send_key('\x03');
    session.expect_output_since(mark, "^C", INTERRUPT_TIMEOUT);
    session.expect_output_since(mark, PROMPT, INTERRUPT_TIMEOUT);
    let window = session.content_since(mark);
    assert!(
        !window.contains("spinner done"),
        "the killed pipeline must never reach its own ending line, got:\n{window}"
    );

    let after_kill = session.mark();
    session.send_line("cat /bin/shell | wc");
    session.expect_output_since(after_kill, PROMPT, COUNT_TIMEOUT);
    let after_window = session.content_since(after_kill);
    assert!(
        counts(&after_window).is_some(),
        "the next pipeline must run after the interrupt, window tail:\n{}",
        window_tail(&after_window)
    );
}

fn repeated_pipelines_free_their_pipes(session: &mut QemuSession) {
    for run in 0..REPEATS {
        let mark = session.mark();
        session.send_line("cat /bin/shell | wc");
        session.expect_output_since(mark, PROMPT, REPEAT_TIMEOUT);
        let window = session.content_since(mark);
        assert!(
            counts(&window).is_some(),
            "pipeline run {run} of {REPEATS} must report counts (a leaked pipe slot would answer TableFull), window tail:\n{}",
            window_tail(&window)
        );
    }
}

fn an_unknown_stage_starts_nothing(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("cat /bin/shell | nosuchprog");
    session.expect_output_since(mark, "Unknown command: nosuchprog", INTERRUPT_TIMEOUT);
    session.expect_output_since(mark, PROMPT, INTERRUPT_TIMEOUT);
    let window = session.content_since(mark);
    assert!(
        counts(&window).is_none(),
        "nothing may produce counts when a stage fails to resolve, got:\n{window}"
    );
}

fn a_built_in_stage_is_refused(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("ls | wc");
    session.expect_output_since(mark, "Built-in cannot be piped: ls", INTERRUPT_TIMEOUT);
    session.expect_output_since(mark, PROMPT, INTERRUPT_TIMEOUT);
    let window = session.content_since(mark);
    assert!(
        counts(&window).is_none(),
        "a refused pipeline must produce no counts, got:\n{window}"
    );
}

fn a_bare_cat_prints_help(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("cat");
    session.expect_output_since(mark, "usage: cat", INTERRUPT_TIMEOUT);
    session.expect_output_since(mark, PROMPT, INTERRUPT_TIMEOUT);
}

fn a_background_pipeline_reports_finished_once(session: &mut QemuSession) {
    let mark = session.mark();
    session.send_line("cat /bin/shell | wc &");
    session.expect_output_since(mark, "cat | wc started", COUNT_TIMEOUT);
    session.expect_output_since(mark, PROMPT, COUNT_TIMEOUT);

    let after = session.mark();
    let deadline = Instant::now() + BACKGROUND_TIMEOUT;
    let mut finished = false;
    while Instant::now() < deadline {
        let mark = session.mark();
        session.send_line("sleep");
        session.expect_output_since(mark, PROMPT, COUNT_TIMEOUT);
        if session.content_since(after).contains("cat | wc finished") {
            finished = true;
            break;
        }
    }
    assert!(
        finished,
        "the background pipeline must announce finished at a prompt boundary"
    );
    let window = session.content_since(after);
    let announcements = window
        .lines()
        .filter(|line| line.starts_with("cat | wc finished"))
        .count();
    assert_eq!(
        announcements, 1,
        "finished must print exactly once, got {announcements}:\n{window}"
    );
}
