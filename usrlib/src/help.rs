use alloc::string::String;

pub struct Command {
    pub name: &'static str,
    pub usage: &'static str,
    pub summary: &'static str,
}

pub struct Spec {
    pub name: &'static str,
    pub summary: &'static str,
    pub usage: &'static [&'static str],
    pub commands: &'static [Command],
    pub examples: &'static [&'static str],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Topic<'a> {
    Overview,
    Named(&'a str),
}

pub fn wants_help<'a>(args: &[&'a str]) -> Option<Topic<'a>> {
    if args.get(1) != Some(&"help") {
        return None;
    }
    Some(match args.get(2) {
        Some(&topic) => Topic::Named(topic),
        None => Topic::Overview,
    })
}

pub fn render(spec: &Spec, topic: Topic<'_>) -> String {
    render_with(spec, topic, spec.commands)
}

pub fn render_with(spec: &Spec, topic: Topic<'_>, commands: &[Command]) -> String {
    match topic {
        Topic::Overview => overview(spec, commands),
        Topic::Named(name) => match commands.iter().find(|command| command.name == name) {
            Some(command) => command_help(spec, command),
            None => {
                let mut text = String::from("unknown help topic: ");
                text.push_str(name);
                text.push_str("\n\n");
                text.push_str(&overview(spec, commands));
                text
            }
        },
    }
}

pub fn usage_error(spec: &Spec) -> String {
    let mut text = String::new();
    for line in spec.usage {
        push_line(&mut text, "usage: ");
        text.push_str(line);
    }
    push_line(&mut text, "try: ");
    text.push_str(spec.name);
    text.push_str(" help");
    text
}

fn overview(spec: &Spec, commands: &[Command]) -> String {
    let mut text = String::new();
    text.push_str(spec.name);
    text.push_str(" - ");
    text.push_str(spec.summary);
    for line in spec.usage {
        push_line(&mut text, "usage: ");
        text.push_str(line);
    }
    if !commands.is_empty() {
        push_line(&mut text, "commands:");
        for command in commands {
            push_line(&mut text, "  ");
            text.push_str(command.name);
            if !command.summary.is_empty() {
                text.push_str(" - ");
                text.push_str(command.summary);
            }
        }
    }
    if !spec.examples.is_empty() {
        push_line(&mut text, "examples:");
        for example in spec.examples {
            push_line(&mut text, "  ");
            text.push_str(example);
        }
    }
    text
}

fn command_help(spec: &Spec, command: &Command) -> String {
    let mut text = String::new();
    text.push_str(spec.name);
    text.push(' ');
    text.push_str(command.name);
    if !command.summary.is_empty() {
        text.push_str(" - ");
        text.push_str(command.summary);
    }
    push_line(&mut text, "usage: ");
    text.push_str(spec.name);
    text.push(' ');
    text.push_str(command.name);
    if !command.usage.is_empty() {
        text.push(' ');
        text.push_str(command.usage);
    }
    text
}

fn push_line(text: &mut String, prefix: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(prefix);
}

#[cfg(test)]
mod tests {
    use super::{Command, Spec, Topic, render, render_with, usage_error, wants_help};

    const SPEC: Spec = Spec {
        name: "arp",
        summary: "send and answer ARP queries",
        usage: &["arp who-has <tip> [from <sip>]", "arp respond <ip> [secs]"],
        commands: &[Command {
            name: "who-has",
            usage: "<tip> [from <sip>]",
            summary: "ask which hardware address owns a tip",
        }],
        examples: &["arp who-has 10.0.2.15"],
    };

    const BARE: Spec = Spec {
        name: "exiter",
        summary: "exit with a code or panic",
        usage: &["exiter [code|panic]"],
        commands: &[],
        examples: &[],
    };

    #[test]
    fn a_bare_call_is_not_a_help_request() {
        assert_eq!(wants_help(&[]), None);
        assert_eq!(wants_help(&["arp"]), None);
        assert_eq!(wants_help(&["arp", "who-has", "10.0.2.15"]), None);
    }

    #[test]
    fn help_as_the_first_argument_selects_a_topic() {
        assert!(matches!(wants_help(&["arp", "help"]), Some(Topic::Overview)));
        assert!(matches!(
            wants_help(&["arp", "help", "who-has"]),
            Some(Topic::Named("who-has"))
        ));
        assert_eq!(wants_help(&["arp", "respond", "help"]), None);
    }

    #[test]
    fn the_overview_lists_usage_commands_and_examples() {
        assert_eq!(
            render(&SPEC, Topic::Overview),
            "arp - send and answer ARP queries\n\
             usage: arp who-has <tip> [from <sip>]\n\
             usage: arp respond <ip> [secs]\n\
             commands:\n\
             \x20 who-has - ask which hardware address owns a tip\n\
             examples:\n\
             \x20 arp who-has 10.0.2.15"
        );
    }

    #[test]
    fn a_known_topic_renders_the_command_with_its_usage() {
        assert_eq!(
            render(&SPEC, Topic::Named("who-has")),
            "arp who-has - ask which hardware address owns a tip\n\
             usage: arp who-has <tip> [from <sip>]"
        );
    }

    #[test]
    fn an_unknown_topic_renders_the_notice_then_the_overview() {
        assert_eq!(
            render(&SPEC, Topic::Named("bogus")),
            "unknown help topic: bogus\n\n\
             arp - send and answer ARP queries\n\
             usage: arp who-has <tip> [from <sip>]\n\
             usage: arp respond <ip> [secs]\n\
             commands:\n\
             \x20 who-has - ask which hardware address owns a tip\n\
             examples:\n\
             \x20 arp who-has 10.0.2.15"
        );
    }

    #[test]
    fn the_usage_error_keeps_the_usage_prefix_and_offers_help() {
        assert_eq!(
            usage_error(&BARE),
            "usage: exiter [code|panic]\ntry: exiter help"
        );
    }

    #[test]
    fn a_spec_without_commands_or_examples_renders_a_plain_overview() {
        assert_eq!(
            render(&BARE, Topic::Overview),
            "exiter - exit with a code or panic\nusage: exiter [code|panic]"
        );
    }

    #[test]
    fn render_with_takes_a_runtime_command_list() {
        let dynamic = [Command {
            name: "alloc",
            usage: "",
            summary: "",
        }];
        assert_eq!(
            render_with(&BARE, Topic::Overview, &dynamic),
            "exiter - exit with a code or panic\nusage: exiter [code|panic]\ncommands:\n  alloc"
        );
        assert_eq!(
            render_with(&BARE, Topic::Named("alloc"), &dynamic),
            "exiter alloc\nusage: exiter alloc"
        );
        assert!(render_with(&BARE, Topic::Named("nope"), &dynamic)
            .starts_with("unknown help topic: nope"));
    }
}
