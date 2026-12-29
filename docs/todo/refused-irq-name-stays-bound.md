---
priority: low
date: 2026-12-29
trigger: an explicit unbind call or a Drop on EventSource lands, or a daemon must retry a subscription on another line after a refusal
---

# A refused `irq/<n>` name stays bound until the daemon ends

Since `system::irq::is_subscribable` moved out of the daemons, `ne2kd`
and `uartd` bind the `irq/<n>` `EventSource` name first and call
`irq_subscribe` second; the kernel judges the line, and a refusal is
answered by the daemon falling back to poll-only mode. `EventSource`
has no `Drop` implementation (`usrlib/src/ipc/service.rs`), so the
refused name stays bound in the kernel registry until the daemon ends
— one dead binding per refused line, harmless while the daemon lives
its normal single-subscription life. Review round one of PR #258
flagged it.

The bind-first order is a requirement, not a leftover pre-check.
`subscribe` unmasks the line and registers the handler with
`auto_unmask = false` (`kernel/src/platform/interrupt.rs`), and
dispatch masks the line again on every interrupt; the handler delivers
the event to the name, and `deliver_to_service` drops the event when
no task holds the name (`kernel/src/ipc/ipc_manager.rs`). The driver
calls `irq_clear` — the only re-arm path — after it receives an
event. Unmasking before the name is bound therefore drops the first
event and leaves the line masked, which stops the driver. The fix is
an explicit unbind on refusal (an unbind call, or a `Drop` on
`EventSource`), never a re-order of bind and subscribe.
