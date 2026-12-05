---
priority: normal
date: 2026-12-05
trigger: the next change that must compare release kernel sizes
---

# Replace the manual kernel-size comparison with an automated check

`plans/syscall-host-seam.md` Risks ("Binary size on x86_32") asked for a manual
before/after release-size comparison recorded in the impl log. Executing it
proved brittle: the recorded numbers went stale as the branch moved, a rise
needed a rebuild of every intermediate commit to attribute, and the meaning of
the result depended on which base the author picked (PR #208 recorded
268,796 B at `325cf5f` while the real merge-base `08ff6c7` was never built —
maintainer waiver in review reply 4807738170).

Remove the manual size comparison from plan-style documents, or replace it with
an automated check: a `cargo xtask` subcommand or CI step that builds both
release kernels and reports (or fails on a rise past a threshold) against a
base the script picks, so attribution comes for free. Until then, size notes
in impl logs state recorded numbers without claiming attribution to a base.
