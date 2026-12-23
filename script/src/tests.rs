use crate::{ErrorKind, Host, Interpreter, Limits, Outcome, Value};
use std::cell::RefCell;
use std::rc::Rc;

struct Capture(Rc<RefCell<String>>);

impl Host for Capture {
    fn print(&mut self, text: &str) {
        self.0.borrow_mut().push_str(text);
    }
}

fn interpreter(limits: Limits) -> (Interpreter<Capture>, Rc<RefCell<String>>) {
    let output = Rc::new(RefCell::new(String::new()));
    (Interpreter::new(Capture(output.clone()), limits), output)
}

fn run(source: &str) -> Result<Outcome, ErrorKind> {
    interpreter(Limits::default()).0.run(source).map_err(|error| error.kind)
}

fn shows(source: &str) -> String {
    match run(source) {
        Ok(Outcome::Value(value)) => value.to_string(),
        other => format!("{other:?}"),
    }
}

#[test]
fn operators_follow_the_usual_precedence() {
    assert_eq!(shows("1 + 2 * 3"), "7");
    assert_eq!(shows("(1 + 2) * 3"), "9");
    assert_eq!(shows("-10 + 3"), "-7");
    assert_eq!(shows("val x = 3; x -1"), "2");
    assert_eq!(shows("val x = 3; -x"), "-3");
    assert_eq!(shows("1 < 2 && !(2 < 1) || false"), "true");
    assert_eq!(shows("-9223372036854775808"), "-9223372036854775808");
    assert_eq!(shows(""), "null");
}

#[test]
fn newlines_end_statements_and_leading_dots_continue_them() {
    assert_eq!(shows("val x = 5\nx + 1"), "6");
    assert_eq!(shows("val x = 1 +\n 2\nx"), "3");
    assert_eq!(shows("[1, 2, 3]\n  .map { it * 2 }\n  .filter { it > 2 }"), "[4, 6]");
    assert_eq!(shows("// a\nval a = [1] /* b\n c */\n[a.size, 2]"), "[1, 2]");
    assert_eq!(shows("#!/bin/rxs\n7"), "7");
}

#[test]
fn val_is_fixed_and_var_is_not() {
    assert_eq!(shows("var x = 1; x = 2; x += 3; x -= 1; x"), "4");
    assert_eq!(run("val x = 1; x = 2"), Err(ErrorKind::Immutable("x".into())));
    assert_eq!(run("x = 2"), Err(ErrorKind::Undefined("x".into())));
    assert_eq!(shows("val x = 1; { val x = 2 }.call(); x"), "1");
}

#[test]
fn conditionals_are_messages_with_an_optional_else() {
    assert_eq!(shows("(1 < 2).ifTrue { 10 } else { 20 }"), "10");
    assert_eq!(shows("(1 > 2).ifTrue { 10 }"), "null");
    assert_eq!(shows("(1 > 2).ifTrue { 10 }\nelse {\n 20\n}"), "20");
    assert_eq!(shows("true.ifFalse { 1 } else { 2 }"), "2");
    let chain = "val n = 7\n(n < 5).ifTrue { \"low\" } else (n < 10).ifTrue { \"mid\" } else { \"high\" }";
    assert_eq!(shows(chain), "mid");
    assert_eq!(
        run("1.ifTrue { 10 }"),
        Err(ErrorKind::Type { expected: "Bool", found: "Int" })
    );
}

#[test]
fn lambdas_take_it_or_named_parameters_and_reach_outer_variables() {
    assert_eq!(shows("var x = 0; { x < 3 }.whileTrue { x += 1 }; x"), "3");
    assert_eq!(shows("var s = 0; (1..4).each { s += it }; s"), "10");
    assert_eq!(shows("var n = 0; 3.times { n += it }; n"), "3");
    assert_eq!(shows("val add = { a, b -> a + b }; add(2, 3) + add.call(1, 1)"), "7");
    assert_eq!(shows("[1, 2].map { (it > 1).ifTrue { it * 10 } else { it } }"), "[1, 20]");
}

#[test]
fn functions_return_their_last_value_or_leave_early() {
    assert_eq!(shows("fun double(n) { n * 2 }\ndouble(21)"), "42");
    assert_eq!(shows("print(later(1))\nfun later(n) { n + 1 }"), "null");
    let clamp = "fun clamp(x) {\n (x < 0).ifTrue { return 0 }\n x\n}\n";
    assert_eq!(shows(&format!("{clamp}clamp(-5) + clamp(5)")), "5");
    let find = "fun find() { [1, 2, 3].each { (it == 2).ifTrue { return it * 100 } }; 0 }\n";
    assert_eq!(shows(&format!("{find}find() + 1")), "201");
    assert_eq!(run("fun make() { { return 1 } }\nval b = make(); b()"), Err(ErrorKind::DeadReturn));
    assert_eq!(shows("fun none() { return }\nnone()"), "null");
}

#[test]
fn extensions_add_messages_to_types() {
    let unless = "fun Bool.ifNotTrue(body) { this.not().ifTrue { body() } }\n";
    assert_eq!(shows(&format!("{unless}(2 <= 1).ifNotTrue {{ 5 }}")), "5");
    let sum = "fun List.sum() { var total = 0; this.each { total += it }; total }\n";
    assert_eq!(shows(&format!("{sum}[1, 2, 3].sum + [4].sum()")), "10");
    let leave = format!("{unless}fun f() {{ false.ifNotTrue {{ return 1 }}; 2 }}\nf()");
    assert_eq!(shows(&leave), "1");
    assert!(matches!(run("fun List.size() { 0 }"), Err(ErrorKind::Extension(_))));
    assert!(matches!(run("fun Nope.x() { 0 }"), Err(ErrorKind::Extension(_))));
    assert!(matches!(run("fun Int.twice() { this * 2 }\n\"a\".twice()"), Err(ErrorKind::NotUnderstood { .. })));
}

#[test]
fn every_listed_built_in_is_understood() {
    let samples = [
        ("Bool", "true"),
        ("Int", "1"),
        ("String", "\"a\""),
        ("List", "[1]"),
        ("Map", "[\"a\": 1]"),
        ("Range", "(0..1)"),
        ("Block", "{ true }"),
    ];
    for (kind, sample) in samples {
        for selector in crate::vm::built_in_messages(kind) {
            let understood = ["", "{ false }", "0", "0, 0", "\"a\""].iter().any(|arguments| {
                let source = format!("{sample}.{selector}({arguments})");
                let limits = Limits { steps: Some(1000), ..Limits::default() };
                let result = interpreter(limits).0.run(&source);
                !matches!(result.map_err(|error| error.kind), Err(ErrorKind::NotUnderstood { .. }))
            });
            assert!(understood, "{kind}.{selector}");
        }
    }
}

#[test]
fn null_is_skipped_by_safe_calls_and_replaced_by_elvis() {
    assert_eq!(shows("val a = null; a?.size"), "null");
    assert_eq!(shows("val a = null; a?.size ?: 3"), "3");
    assert_eq!(shows("val a = [1]; a?.size ?: missing"), "1");
    assert_eq!(shows("fun f(m) { val v = m[\"k\"] ?: return 0; v }\nf([:]) + f([\"k\": 2])"), "2");
}

#[test]
fn collections_and_templates() {
    let count = "val counts = [:]\n\"a b a\".split(\" \").each { w -> counts[w] = (counts[w] ?: 0) + 1 }\ncounts";
    assert_eq!(shows(count), "[a: 2, b: 1]");
    assert_eq!(shows("val a = [1, 2]; a[0] = 9; a.add(3).add(4)"), "[9, 2, 3, 4]");
    assert_eq!(shows("val n = 2; \"n=$n, next=${n + 1}!\""), "n=2, next=3!");
    assert_eq!(shows("\"${\"in ${1 + 1}\"} \\$x $\""), "in 2 $x $");
    assert_eq!(shows("(0..<3).map { it }"), "[0, 1, 2]");
    assert_eq!(shows("[].type + [:].toString()"), "List[:]");
}

#[test]
fn errors_are_reported_not_panicked() {
    assert_eq!(run("missing"), Err(ErrorKind::Undefined("missing".into())));
    assert_eq!(run("10 / 0"), Err(ErrorKind::DivisionByZero));
    assert_eq!(run("9223372036854775807 + 1"), Err(ErrorKind::Overflow));
    assert_eq!(run("[1][5]"), Err(ErrorKind::OutOfRange));
    assert!(matches!(run("42.nothing"), Err(ErrorKind::NotUnderstood { .. })));
    assert!(matches!(run("1.5"), Err(ErrorKind::Lex(_))));
    assert!(matches!(run("\"open"), Err(ErrorKind::Lex(_))));
    assert!(matches!(run("\"${"), Err(ErrorKind::Parse(_))));
    assert!(matches!(run("(1"), Err(ErrorKind::Parse(_))));
    assert!(matches!(run("}"), Err(ErrorKind::Parse(_))));
}

#[test]
fn error_positions_name_the_line() {
    let error = interpreter(Limits::default()).0.run("val x = 1\n x / 0").unwrap_err();
    assert_eq!(error.to_string(), "2:4: division by zero");
}

#[test]
fn recursion_is_bounded_by_the_frame_limit_not_the_host_stack() {
    assert_eq!(run("fun loop() { loop() }\nloop()"), Err(ErrorKind::Limit("call_depth")));
    let deep = "fun sum(n) { (n == 0).ifTrue { return 0 }; n + sum(n - 1) }\nsum(10000)";
    let limits = Limits { frames: 100_000, ..Limits::default() };
    let result = interpreter(limits).0.run(deep);
    assert_eq!(result, Ok(Outcome::Value(Value::Int(50_005_000))));
}

#[test]
fn nesting_steps_and_chains_are_bounded() {
    for open in ["(", "[", "{", "a(", "\"${"] {
        assert_eq!(run(&open.repeat(5000)), Err(ErrorKind::Limit("nesting")), "{open}");
    }
    assert_eq!(shows(&format!("0{}", " + 1".repeat(50_000))), "50000");
    assert_eq!(shows(&format!("{}true", "!".repeat(50_000))), "true");
    let limits = Limits { steps: Some(1000), ..Limits::default() };
    let result = interpreter(limits).0.run("{ true }.whileTrue { }");
    assert_eq!(result.map_err(|error| error.kind), Err(ErrorKind::Limit("steps")));
}

#[test]
fn deeply_nested_lists_print_and_drop_without_recursing() {
    let printed = shows("var a = []; 100000.times { a = [a] }; a");
    assert_eq!(printed, "[[[[[[[[...]]]]]]]]");
}

#[test]
fn printing_exit_and_state_persist_across_runs() {
    let (mut interpreter, output) = interpreter(Limits::default());
    interpreter.set_arguments(["a".to_string()]);
    interpreter.run("fun greet(who) { print(\"hi $who\") }").unwrap();
    interpreter.run("greet(args[0])").unwrap();
    assert_eq!(*output.borrow(), "hi a\n");
    assert_eq!(interpreter.run("exit(3); print(\"no\")"), Ok(Outcome::Exit(3)));
    assert_eq!(*output.borrow(), "hi a\n");
}

#[test]
fn dropping_the_interpreter_frees_scopes_that_captured_themselves() {
    let (mut interpreter, _) = interpreter(Limits::default());
    let outcome = interpreter.run("val f = { 1 }; f").unwrap();
    let Outcome::Value(Value::Block(closure)) = outcome else {
        panic!("expected a block");
    };
    let watched = Rc::downgrade(&closure);
    drop(closure);
    assert!(watched.upgrade().is_some());
    drop(interpreter);
    assert!(watched.upgrade().is_none());
}
