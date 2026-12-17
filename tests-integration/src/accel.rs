use std::env;
use std::fs;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Accel {
    Kvm,
    Tcg,
}

impl Accel {
    pub fn as_str(self) -> &'static str {
        match self {
            Accel::Kvm => "kvm",
            Accel::Tcg => "tcg",
        }
    }
}

pub const ACCEL_ENV: &str = "ROSX_QEMU_ACCEL";
pub const ICOUNT_ENV: &str = "ROSX_QEMU_ICOUNT";
pub const ICOUNT_ARGS: [&str; 2] = ["-icount", "shift=0,sleep=off"];

pub fn icount_requested() -> bool {
    match env::var(ICOUNT_ENV) {
        Ok(value) => icount_from(&value),
        Err(_) => false,
    }
}

pub fn icount_from(value: &str) -> bool {
    match value {
        "" | "0" | "false" => false,
        "1" | "true" => true,
        other => panic!(
            "{ICOUNT_ENV} must be 0, 1, false or true, got {other:?}; the run refuses to guess"
        ),
    }
}

pub fn requested() -> Option<Accel> {
    match env::var(ACCEL_ENV) {
        Ok(value) => parse(&value),
        Err(_) => None,
    }
}

pub fn parse(value: &str) -> Option<Accel> {
    if value.is_empty() {
        return None;
    }
    match value {
        "kvm" => Some(Accel::Kvm),
        "tcg" => Some(Accel::Tcg),
        other => panic!(
            "{ACCEL_ENV} must be kvm or tcg, got {other:?}; the run refuses to guess an accelerator"
        ),
    }
}

pub fn kvm_usable() -> bool {
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok()
}

pub fn effective(requested: Option<Accel>) -> Accel {
    match requested {
        Some(accel) => accel,
        None => {
            if kvm_usable() {
                Accel::Kvm
            } else {
                Accel::Tcg
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icount_words_map_to_a_flag_and_garbage_is_refused() {
        assert!(!icount_from(""));
        assert!(!icount_from("0"));
        assert!(!icount_from("false"));
        assert!(icount_from("1"));
        assert!(icount_from("true"));
    }

    #[test]
    #[should_panic(expected = "refuses to guess")]
    fn icount_refuses_any_other_word() {
        icount_from("maybe");
    }

    #[test]
    fn accel_names_map_to_the_qemu_accelerator_words() {
        assert_eq!(Accel::Kvm.as_str(), "kvm");
        assert_eq!(Accel::Tcg.as_str(), "tcg");
    }

    #[test]
    fn parse_maps_the_two_words_and_treats_empty_as_unset() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("kvm"), Some(Accel::Kvm));
        assert_eq!(parse("tcg"), Some(Accel::Tcg));
    }

    #[test]
    #[should_panic(expected = "refuses to guess")]
    fn parse_refuses_any_other_word() {
        parse("hvf");
    }

    #[test]
    fn effective_returns_the_request_when_one_made() {
        assert_eq!(effective(Some(Accel::Kvm)), Accel::Kvm);
        assert_eq!(effective(Some(Accel::Tcg)), Accel::Tcg);
    }

    #[test]
    fn effective_without_a_request_matches_the_kvm_probe() {
        assert_eq!(effective(None), if kvm_usable() { Accel::Kvm } else { Accel::Tcg });
    }
}
