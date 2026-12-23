# script

Draft interpreter for the RosX scripting language. `no_std` + `alloc`, no dependencies. Source is
compiled to bytecode and run on a heap-allocated stack machine. The name and syntax are provisional.

```bash
cargo run -p script --example run -- script/examples/tour.rxs
cargo run -p script --example run
cargo test -p script
```

## Language

Kotlin-like syntax over message passing: there are no `if` or `while` keywords.

| Feature | Form |
| :--- | :--- |
| Values | `42`, `"text"`, `"$name ${expr}"`, `true`, `false`, `null`, `[1, 2]`, `["a": 1]`, `[:]`, `0..3`, `0..<3` |
| Variables | `val x = 1` (fixed), `var y = 2`, `y = 3`, `y += 1` |
| Statement end | newline or `;`; a line continues after an operator, inside `()` or `[]`, or before `.`, `?.`, `?:`, `&&`, `\|\|`, `else` |
| Message | `receiver.name(a, b)`, `receiver.name` with no arguments |
| Lambda | `{ a, b -> a + b }`, or `{ it * 2 }`; a trailing lambda is the last argument |
| Conditional | `(x > 0).ifTrue { } else { }`, `else (c).ifTrue { }` to chain |
| Loop | `{ i < 3 }.whileTrue { }`, `3.times { }`, `(0..<3).each { }` |
| Function | `fun add(a, b) { a + b }` |
| Extension | `fun List.sum() { ... this ... }` on `Bool`, `Int`, `String`, `List`, `Map`, `Range`, `Block` |
| Return | `return value` leaves the enclosing function, or the script at top level |
| Null | `a?.name`, `a ?: fallback` |
| Built-in functions | `print(value)`, `exit(code)` |
| Script arguments | `args` |
| Comment | `//`, `/* */` |

| Receiver | Messages |
| :--- | :--- |
| any | `==` `!=` `type` `toString` |
| Int | `+` `-` `*` `/` `%` `<` `<=` `>` `>=` `..` `..<` `times` |
| Bool | `ifTrue` `ifFalse` `&&` `\|\|` `!` |
| String | `+` `size` `[i]` `split` `toInt` |
| List | `size` `[i]` `add` `each` `map` `filter` |
| Map | `size` `[key]` `keys` |
| Range | `size` `each` `map` `filter` |
| Block | `call` `whileTrue` |

Indexes start at 0. Integers are `i64` and overflow is an error. There is no floating point. Map keys
are strings. Extensions cannot replace built-in messages.

## Embedding

Implement `Host`, build an `Interpreter` with `Limits`, call `run`. Variables, functions and
extensions persist between calls, so one interpreter can back a prompt.

## Known gaps

- A lambda with a condition must be in braces to be re-run: `{ i < 3 }.whileTrue { }`.
- A lambda that names no parameter accepts zero or one argument and binds `it` when given one.
- A block stored in a scope it captures forms a cycle that is freed only when the interpreter drops.
- Releasing a very long chain of closures during a run recurses on the host stack.
- Allocation failure aborts; no limit bounds the memory a script takes.
- Source nesting is limited to 12 levels because the parser uses the host stack; a long `else (...)`
  chain counts one level per link.
