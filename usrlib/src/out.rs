#[macro_export]
macro_rules! println {
      () => ($crate::print!("\n"));
      ($($arg:tt)*) => ($crate::print!("{}\n", format_args!($($arg)*)));
  }

#[macro_export]
macro_rules! print {
      ($($arg:tt)*) => ($crate::stdio::print(format_args!($($arg)*)));
  }

#[macro_export]
macro_rules! eprintln {
      () => ($crate::eprint!("\n"));
      ($($arg:tt)*) => ($crate::eprint!("{}\n", format_args!($($arg)*)));
  }

#[macro_export]
macro_rules! eprint {
      ($($arg:tt)*) => ($crate::syscall::Syscall::print(format_args!($($arg)*)));
  }
