---
priority: normal
date: 2026-12-18
trigger: the telnet app is planned
---

# waitable keyboard read for interactive clients

`usrlib::input::read_char` blocks and `try_read_char` polls; neither returns a future a waitset can hold. An interactive client needs a read that returns its pending receive future from `inputd` (a `usrlib` change plus an `inputd` convention, probably no wire change), and a rule for how it coexists with the shell's Ctrl+C watcher.
