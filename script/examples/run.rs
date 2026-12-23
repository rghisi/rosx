use script::{Host, Interpreter, Limits, Outcome, Value};
use std::io::{BufRead, Write};
use std::process::ExitCode;

struct Console;

impl Host for Console {
    fn print(&mut self, text: &str) {
        print!("{text}");
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let mut interpreter = Interpreter::new(Console, Limits::default());
    let Some(path) = arguments.next() else {
        return prompt(&mut interpreter);
    };
    interpreter.set_arguments(arguments);
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("{path}: {error}");
            return ExitCode::FAILURE;
        }
    };
    match interpreter.run(&source) {
        Ok(Outcome::Value(_)) => ExitCode::SUCCESS,
        Ok(Outcome::Exit(code)) => ExitCode::from(u8::try_from(code).unwrap_or(u8::MAX)),
        Err(error) => {
            eprintln!("{path}:{error}");
            ExitCode::FAILURE
        }
    }
}

fn prompt(interpreter: &mut Interpreter<Console>) -> ExitCode {
    let mut lines = std::io::stdin().lock().lines();
    loop {
        print!("> ");
        if std::io::stdout().flush().is_err() {
            return ExitCode::FAILURE;
        }
        let Some(Ok(line)) = lines.next() else {
            return ExitCode::SUCCESS;
        };
        match interpreter.run(&line) {
            Ok(Outcome::Value(Value::Null)) => {}
            Ok(Outcome::Value(value)) => println!("{value}"),
            Ok(Outcome::Exit(code)) => {
                return ExitCode::from(u8::try_from(code).unwrap_or(u8::MAX));
            }
            Err(error) => println!("{error}"),
        }
    }
}
