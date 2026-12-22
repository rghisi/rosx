---
status: decided
date: 2026-12-20
revisit-when: a program needs to redirect its diagnostics, or `2>` is added to the shell
---

## Question
Where does `println!` write once a pipe can be wired?

## Chosen
`println!`/`print!` are stdout and follow the wired pipe. New `eprintln!`/`eprint!` always reach the console through the raw `Print` syscall, as does the panic message. Existing apps keep calling `println!`, so their diagnostics follow a wired stdout; only `cat` and `wc` use `eprintln!` in this plan.

## Alternatives
Keeping `println!` on the console and adding `outln!` for stdout, which would need every app touched to be pipeable.

## Consequences
No stderr redirection. A pipeline's error text appears on the screen, not in the next stage.
