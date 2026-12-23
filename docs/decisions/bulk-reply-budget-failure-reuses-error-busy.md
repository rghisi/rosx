---
status: open
date: 2026-12-21
revisit-when: a `system::pipe` wire revision grows a data-failure code, a bulk-reply budget failure is seen in a live pipeline, or a reader starts distinguishing error codes on bulk reads
---

## Question
What error does `kpiped` answer a live reader when the bulk reply object fails with a `DataError` other than `ConnectionNotFound` — typically `BudgetExceeded`?

## Chosen
A documented reuse of `ERROR_BUSY`. The bytes are already lost when the failure happens (`PipeTable::read` took them from the ring before the reply object was stored), so the reader cannot retry into a correct result; it aborts the read either way. `usrlib`'s read path maps any unexpected error code to a protocol error, so no reader behaviour depends on the choice. The pipe stays alive and the peer is not evicted, which was the point of the round-1 fix.

## Alternatives
A dedicated data-failure code in `system::pipe`: exact, but a wire change that needs maintainer approval and changes no reader behaviour today. Evicting the peer on any `DataError` (the original behaviour): rejected in review — it truncated pipelines silently while the reader stayed alive.

## Consequences
A reader can see `Busy` for a cause it did not literally park for; logs that read the code literally are misled. If budget failures ever appear in live pipelines, the code becomes a signal that deserves its own number.
