# script

Draft interpreter for the RosX scripting language. `no_std` + `alloc`, no dependencies. Source is
compiled to bytecode and run on a heap-allocated stack machine. The name and syntax are provisional.

```bash
cargo run -p script --example run -- script/examples/tour.rxs
cargo run -p script --example run
cargo test -p script
```

## Language

| Feature | Form |
| :--- | :--- |
| Values | `42`, `'text'`, `:symbol`, `true`, `false`, `nil`, `#(1 2 x)`, `#{ name: 'netd' }` |
| Statement end | newline or `.`; a line continues after an operator, keyword, `=`, `,`, inside `()`, `#()`, `#{}`, or before `;` |
| Precedence | unary, then binary (left to right), then keyword |
| Block | `[ :a :b \| a + b ]`, run with `value`, `value:`, `value:value:` |
| Cascade | `list push: 1; push: 2` |
| Definition | `def name [ ... ]`, `def add: a to: b [ ... ]`, called without a receiver |
| Return | `^ value` leaves the enclosing definition, or the script at top level |
| Built-in words | `print: value`, `exit: code` |
| Script arguments | `args` |
| Comment | `#` to end of line, except `#(` and `#{` |

| Receiver | Messages |
| :--- | :--- |
| any | `==` `!=` `class` `asString` `print` |
| Int | `+` `-` `*` `/` `%` `<` `<=` `>` `>=` `timesRepeat:` `to:do:` |
| Bool | `not` `and:` `or:` `ifTrue:` `ifFalse:` `ifTrue:ifFalse:` |
| String | `+` `size` `at:` `split:` `asNumber` `asSymbol` |
| Array | `size` `at:` `at:put:` `push:` `each:` `map:` `select:` |
| Map | `size` `at:` `at:put:` `keys` |
| Block | `value` `whileTrue:` |

Indexes start at 0. Integers are `i64` and overflow is an error. There is no floating point.

## Embedding

Implement `Host`, build an `Interpreter` with `Limits`, call `run`. Variables and definitions
persist between calls, so one interpreter can back a prompt.

## Known gaps

- `ifFalse:` must be on the same line as the `]` that closes the `ifTrue:` block.
- A block stored in a scope it captures forms a cycle that is freed only when the interpreter drops.
- Releasing a very long chain of closures during a run recurses on the host stack.
- Allocation failure aborts; no limit bounds the memory a script takes.
