---
priority: low
date: 2026-12-20
trigger: a use case needs file redirection, or stderr redirection is wanted
---

# `>`, `<`, `2>` and `|&` are not shell operators

The stdio table of `plans/kernel-pipes.md` is an enum of console and pipe. A file variant, or a shell-side bridge process, would give `>` and `<`. `2>` needs a separate stderr end, which `eprintln!` does not have.
