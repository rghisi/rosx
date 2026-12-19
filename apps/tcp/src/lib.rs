#![no_std]

extern crate alloc;

use alloc::string::String;

pub const USAGE: &str = "usage: tcp <ip> <port> [text]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arguments {
    pub address: [u8; 4],
    pub port: u16,
    pub text: Option<String>,
}

fn parse_address(text: &str) -> Option<[u8; 4]> {
    let mut parts = text.split('.');
    let mut address = [0u8; 4];
    for part in address.iter_mut() {
        let piece = parts.next()?;
        if piece.is_empty() || piece.len() > 3 || !piece.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let value: u16 = piece.parse().ok()?;
        if value > 255 {
            return None;
        }
        *part = value as u8;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(address)
}

pub fn parse_arguments(requested: &[&str]) -> Option<Arguments> {
    if requested.len() < 2 || requested.len() > 3 {
        return None;
    }
    let address = parse_address(requested[0])?;
    let port: u16 = requested[1].parse().ok()?;
    if port == 0 {
        return None;
    }
    let text = requested.get(2).map(|text| String::from(*text));
    Some(Arguments { address, port, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_parse_with_and_without_text() {
        let parsed = parse_arguments(&["10.0.2.2", "80", "hello"]).expect("parses");
        assert_eq!(parsed.address, [10, 0, 2, 2]);
        assert_eq!(parsed.port, 80);
        assert_eq!(parsed.text.as_deref(), Some("hello"));
        let parsed = parse_arguments(&["0.0.0.0", "65535"]).expect("parses");
        assert_eq!(parsed.address, [0, 0, 0, 0]);
        assert_eq!(parsed.port, 65535);
        assert_eq!(parsed.text, None);
    }

    #[test]
    fn bad_shapes_answer_none() {
        assert_eq!(parse_arguments(&[]), None);
        assert_eq!(parse_arguments(&["10.0.2.2"]), None);
        assert_eq!(parse_arguments(&["10.0.2.2", "80", "a", "b"]), None);
    }

    #[test]
    fn bad_addresses_answer_none() {
        for text in [
            "", "10.0.2", "10.0.0.2.5", "256.0.0.1", "10.0.0.x", "10.0.0.", "010.0.0.1x",
            "10.0.0. 2",
        ] {
            assert_eq!(parse_arguments(&[text, "80"]), None, "accepted {text:?}");
        }
        assert!(parse_address("000.000.000.000").is_some());
    }

    #[test]
    fn bad_ports_answer_none() {
        for text in ["0", "65536", "-1", "8x", ""] {
            assert_eq!(
                parse_arguments(&["10.0.2.2", text]),
                None,
                "accepted port {text:?}"
            );
        }
    }

    #[test]
    fn usage_line_names_the_form() {
        assert_eq!(USAGE, "usage: tcp <ip> <port> [text]");
    }
}
