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
fn evaluates_literals_and_left_to_right_operators() {
    assert_eq!(shows("42"), "42");
    assert_eq!(shows("-10 + 3"), "-7");
    assert_eq!(shows("1 + 2 * 3"), "9");
    assert_eq!(shows("1 + (2 * 3)"), "7");
    assert_eq!(shows("x = 3\nx -1"), "2");
    assert_eq!(shows("#(3 -1) at: 1"), "-1");
    assert_eq!(shows(""), "nil");
}

#[test]
fn newline_and_dot_both_end_a_statement() {
    assert_eq!(shows("x = 5. x + 1"), "6");
    assert_eq!(shows("x = 5\nx == 5"), "true");
    assert_eq!(shows("x = 1 +\n 2\nx"), "3");
}

#[test]
fn comments_leave_array_literals_alone() {
    assert_eq!(shows("# note\n 7"), "7");
    assert_eq!(shows("#(1 2 3) size # trailing"), "3");
    assert_eq!(shows("#{ name: 'netd', mem: 4096 } at: :name"), "netd");
}

#[test]
fn conditionals_demand_booleans() {
    assert_eq!(shows("true ifTrue: [ 10 ] ifFalse: [ 20 ]"), "10");
    assert_eq!(
        run("1 ifTrue: [ 10 ]"),
        Err(ErrorKind::Type { expected: "Bool", found: "Int" })
    );
}

#[test]
fn blocks_read_and_write_outer_variables() {
    assert_eq!(shows("x = 0. [ x < 3 ] whileTrue: [ x = x + 1 ]. x"), "3");
    assert_eq!(shows("s = 0. 1 to: 4 do: [ :i | s = s + i ]. s"), "10");
    assert_eq!(shows("n = 0. 3 timesRepeat: [ n = n + 2 ]. n"), "6");
    assert_eq!(shows("add = [ :a :b | a + b ]. add value: 2 value: 3"), "5");
    assert_eq!(shows("[ :exit ] value"), ":exit");
}

#[test]
fn collections_iterate_through_blocks() {
    assert_eq!(shows("#(1 2 3 4) select: [ :n | n > 2 ]"), "#(3 4)");
    assert_eq!(shows("#(1 2) map: [ :n | n * 10 ]"), "#(10 20)");
    assert_eq!(shows("a = #(1 2). a push: 3; push: 4; size"), "4");
    assert_eq!(shows("a = #(1)\na push: 2\n  ; push: 3\n  ; size"), "3");
    assert_eq!(shows("a = #(1). a each: [ :x | a size < 3 ifTrue: [ a push: x ] ]. a"), "#(1 1 1)");
}

#[test]
fn definitions_are_words_without_a_receiver() {
    assert_eq!(shows("def double: n [ ^ n * 2 ]. double: 21"), "42");
    assert_eq!(shows("print: (later: 1)\ndef later: n [ n + 1 ]"), "2");
    assert_eq!(shows("def add: a to: b [ a + b ]\n add: 1 to: 2"), "3");
    assert_eq!(shows("def answer [ 42 ]. answer + 0"), "42");
}

#[test]
fn caret_leaves_the_enclosing_definition() {
    let source = "def clamp: x [ x < 0 ifTrue: [ ^ 0 ]. x ]\n";
    assert_eq!(shows(&format!("{source}clamp: -5")), "0");
    assert_eq!(shows(&format!("{source}clamp: 5")), "5");
    let find = "def find [ #(1 2 3) each: [ :n | n == 2 ifTrue: [ ^ n * 100 ] ]. 0 ]\n";
    assert_eq!(shows(&format!("{find}find + 1")), "201");
    assert_eq!(shows("def make [ [ ^ 1 ] ]. b = make. b value"), "Err(DeadReturn)");
}

#[test]
fn errors_are_reported_not_panicked() {
    assert_eq!(run("missing"), Err(ErrorKind::Undefined("missing".into())));
    assert_eq!(run("10 / 0"), Err(ErrorKind::DivisionByZero));
    assert_eq!(run("9223372036854775807 + 1"), Err(ErrorKind::Overflow));
    assert_eq!(run("#(1) at: 5"), Err(ErrorKind::OutOfRange));
    assert!(matches!(run("42 nonexistentMsg"), Err(ErrorKind::NotUnderstood { .. })));
    assert!(matches!(run("1.5"), Err(ErrorKind::Lex(_))));
    assert!(matches!(run("'open"), Err(ErrorKind::Lex(_))));
    assert!(matches!(run("(1"), Err(ErrorKind::Parse(_))));
}

#[test]
fn error_positions_name_the_line() {
    let error = interpreter(Limits::default()).0.run("x = 1\n x / 0").unwrap_err();
    assert_eq!(error.to_string(), "2:4: division by zero");
}

#[test]
fn recursion_is_bounded_by_the_frame_limit_not_the_host_stack() {
    assert_eq!(run("def loop [ loop ]. loop"), Err(ErrorKind::Limit("call_depth")));
    let deep = "def sum: n [ n == 0 ifTrue: [ ^ 0 ]. n + (sum: n - 1) ]. sum: 10000";
    let limits = Limits { frames: 100_000, ..Limits::default() };
    let result = interpreter(limits).0.run(deep);
    assert_eq!(result, Ok(Outcome::Value(Value::Int(50_005_000))));
}

#[test]
fn nesting_steps_and_chains_are_bounded() {
    let nested = format!("{}1{}", "(".repeat(5000), ")".repeat(5000));
    assert_eq!(run(&nested), Err(ErrorKind::Limit("nesting")));
    assert_eq!(shows(&format!("0{}", " + 1".repeat(50_000))), "50000");
    let limits = Limits { steps: Some(1000), ..Limits::default() };
    let result = interpreter(limits).0.run("[ true ] whileTrue: [ ]");
    assert_eq!(result.map_err(|error| error.kind), Err(ErrorKind::Limit("steps")));
}

#[test]
fn deeply_nested_arrays_print_and_drop_without_recursing() {
    let printed = shows("a = #(). 100000 timesRepeat: [ a = #(a) ]. a");
    assert_eq!(printed, "#(#(#(#(#(#(#(#(...))))))))");
}

#[test]
fn printing_exit_and_state_persist_across_runs() {
    let (mut interpreter, output) = interpreter(Limits::default());
    interpreter.set_arguments(["a".to_string()]);
    interpreter.run("def greet: who [ print: 'hi ' + who ]").unwrap();
    interpreter.run("greet: (args at: 0)").unwrap();
    assert_eq!(*output.borrow(), "hi a\n");
    assert_eq!(interpreter.run("exit: 3. print: 'no'"), Ok(Outcome::Exit(3)));
    assert_eq!(*output.borrow(), "hi a\n");
}

#[test]
fn dropping_the_interpreter_frees_scopes_that_captured_themselves() {
    let (mut interpreter, _) = interpreter(Limits::default());
    let outcome = interpreter.run("f = [ 1 ]. f").unwrap();
    let Outcome::Value(Value::Block(closure)) = outcome else {
        panic!("expected a block");
    };
    let watched = Rc::downgrade(&closure);
    drop(closure);
    assert!(watched.upgrade().is_some());
    drop(interpreter);
    assert!(watched.upgrade().is_none());
}
