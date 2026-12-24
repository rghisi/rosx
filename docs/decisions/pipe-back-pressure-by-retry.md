---
status: decided
date: 2026-12-23
revisit-when: polling shows in a measurement, or a writer is seen to starve
---

## Question
What happens to a writer when the one parked write of a pipe is taken, or the `kpiped` mailbox is full?

## Chosen
The send answers at once whether it was accepted (`Busy`, or `IpcSendError::ConnectionCongested`). `usrlib::stdio` keeps the bytes, waits (a yield, then 1 to 8 ms of sleep) and sends again, without an attempt limit (the maintainer, 2026-12-23).

## Alternatives
A writer queue in `kpiped`: kernel memory grows with the number of writers. A blocking send: it can block for other causes, such as a dead receiver or a missing mailbox. A notification when room is free: it moves the list of writers to another place, and that list still needs a bound, with a fallback when it is full.

## Consequences
Waiting writers poll. The retry gives no order between writers, so one writer can wait a long time; it loses no data, and a parked write is sure to complete. A reader that dies without notice leaves writers retrying instead of parked until the shell closes the end.
