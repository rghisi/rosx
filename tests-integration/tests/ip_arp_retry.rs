use std::time::{Duration, Instant};

use tests_integration::qemu::QemuSession;
use tests_integration::shared::start_ipd;

const BOOT_BUDGET: Duration = Duration::from_secs(240);
const COMMAND_BUDGET: Duration = Duration::from_secs(120);
const INPUT_ATTEMPTS: usize = 5;
const MIN_ELAPSED: Duration = Duration::from_millis(2_500);
const MAX_ELAPSED: Duration = Duration::from_secs(8);

#[test]
fn an_unanswered_on_link_ping_reports_unreachable_without_other_traffic() {
    if !tests_integration::arch::requires_ne2k("an_unanswered_on_link_ping_reports_unreachable_without_other_traffic") {
        return;
    }
    let mut session = QemuSession::spawn_ne2k_isa("230.0.0.2:19435");
    session.expect_output("rose>", BOOT_BUDGET);
    start_ipd(&mut session);

    session.run_command(
        "ip config 10.9.9.1/24",
        |delta| delta.contains("ip configured 10.9.9.1/24 gw none"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );

    let started = Instant::now();
    let ping = session.run_command(
        "ip ping 10.9.9.99 2",
        |delta| delta.contains("% loss"),
        INPUT_ATTEMPTS,
        COMMAND_BUDGET,
    );
    let elapsed = started.elapsed();

    eprintln!("ARP RETRY: elapsed {elapsed:?}\n{ping}\nEND");
    assert!(
        ping.contains("Destination Host Unreachable"),
        "the give-up never reached the ping client with no other traffic; elapsed {elapsed:?}\n{ping}"
    );
    assert!(
        elapsed >= MIN_ELAPSED,
        "the give-up landed before three attempts at one second could run; elapsed {elapsed:?}\n{ping}"
    );
    assert!(
        elapsed <= MAX_ELAPSED,
        "the give-up took longer than the attempt schedule allows; elapsed {elapsed:?}\n{ping}"
    );
}
