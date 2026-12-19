use std::time::Duration;

use tests_integration::qemu::QemuSession;

const BOOT_BUDGET: Duration = Duration::from_secs(240);
const RUN_BUDGET: Duration = Duration::from_secs(60);
const LAST_LINE: &str = "waitset complete: 3 rounds ok";
const ORDER_LINE: &str = "waitset timer: order ok";
const EVENT_LINES: [&str; 3] = [
    "waitset timer: event 77",
    "waitset timer: event 88",
    "waitset timer: event 99",
];
const CANCEL_LINES: [&str; 8] = [
    "waitset cancel: receive swallow fixed ok",
    "waitset cancel: accept swallow fixed ok",
    "waitset cancel: timer silent ok",
    "waitset cancel: completed refused ok",
    "waitset cancel: completed message refused ok",
    "waitset cancel: child detached ok",
    "waitset cancel: waitset refused ok",
    "waitset cancel: double consumed ok",
];

fn find_in_order(content: &str, needle: &str, from: usize) -> Option<usize> {
    content[from..].find(needle).map(|position| from + position)
}

#[test]
fn a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order() {
    let mut session = QemuSession::spawn();
    session.expect_output("rose>", BOOT_BUDGET);

    let mark = session.mark();
    session.send_line("waitset");
    if let Err(output_tail) =
        session.wait_until_since(mark, |delta| delta.contains(LAST_LINE), RUN_BUDGET)
    {
        panic!(
            "timed out after {RUN_BUDGET:?} waiting for {LAST_LINE:?}; output tail:\n{output_tail}"
        );
    }

    let content = session.content_since(mark);
    let mut cursor = 0;
    for expected in EVENT_LINES {
        let position = find_in_order(&content, expected, cursor).unwrap_or_else(|| {
            panic!(
                "the waitset demo never reported {expected:?} after offset {cursor}; output:\n{content}"
            )
        });
        cursor = position + expected.len();
    }
    assert!(
        content.contains(ORDER_LINE),
        "the timer round did not verdict ok; output:\n{content}"
    );
    let mut cursor = 0;
    for expected in CANCEL_LINES {
        let position = find_in_order(&content, expected, cursor).unwrap_or_else(|| {
            panic!(
                "the cancel demo never reported {expected:?} after offset {cursor}; output:\n{content}"
            )
        });
        cursor = position + expected.len();
    }
    assert!(
        !content.contains("fail"),
        "the waitset demo reported a failure; output:\n{content}"
    );
}
