#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use system::ipc_registry::IPC_OWNER_KERNEL;
use system::ipc_registry::IPC_SERVICE_STATE_KERNEL;
use usrlib::error::IpcRegistryError;
use usrlib::help;
use usrlib::help::Command;
use usrlib::help::Spec;
use usrlib::ipc::ipc_list_classes;
use usrlib::ipc::ipc_list_services;
use usrlib::ipc::IpcService;
use usrlib::println;

const SPEC: Spec = Spec {
    name: "ipc",
    summary: "list the bound service registry: classes, services and their links",
    usage: &["ipc classes", "ipc ls [class]", "ipc tree"],
    commands: &[
        Command {
            name: "classes",
            usage: "",
            summary: "list every class that has a bound service",
        },
        Command {
            name: "ls",
            usage: "[class]",
            summary: "list the services of one class, or of every class",
        },
        Command {
            name: "tree",
            usage: "",
            summary: "list every service with the services its group links to",
        },
    ],
    examples: &["ipc ls legacy", "ipc tree"],
};

fn owner_field(owner: u32) -> String {
    if owner == IPC_OWNER_KERNEL {
        String::from("kernel")
    } else {
        format!("{owner}")
    }
}

fn state_name(state: u8) -> &'static str {
    if state == IPC_SERVICE_STATE_KERNEL {
        "kernel"
    } else {
        "bound"
    }
}

fn links_field(service: &IpcService) -> String {
    if service.links.is_empty() {
        return String::from("-");
    }
    let mut field = service.links.join(", ");
    if service.links_overflow {
        field.push_str(", +");
    }
    field
}

fn print_header() {
    println!("{:<32} {:<6} {:<7} {}", "PATH", "OWNER", "STATE", "LINKS");
}

fn print_row(service: &IpcService) {
    println!(
        "{:<32} {:<6} {:<7} {}",
        service.path,
        owner_field(service.owner),
        state_name(service.state),
        links_field(service)
    );
}

fn list_error(class: Option<&str>, error: IpcRegistryError) {
    match class {
        Some(class) => println!("ipc list failed for {class}: {error}"),
        None => println!("ipc list failed: {error}"),
    }
}

fn list_class(class: &str) {
    match ipc_list_services(class) {
        Err(error) => list_error(Some(class), error),
        Ok(services) if services.is_empty() => println!("no services in class: {class}"),
        Ok(services) => {
            print_header();
            for service in &services {
                print_row(service);
            }
        }
    }
}

fn list_all() {
    let classes = match ipc_list_classes() {
        Ok(classes) => classes,
        Err(error) => {
            list_error(None, error);
            return;
        }
    };
    if classes.is_empty() {
        println!("no services bound");
        return;
    }
    print_header();
    for class in &classes {
        match ipc_list_services(class) {
            Ok(services) => {
                for service in &services {
                    print_row(service);
                }
            }
            Err(error) => list_error(Some(class), error),
        }
    }
}

fn tree() {
    let classes = match ipc_list_classes() {
        Ok(classes) => classes,
        Err(error) => {
            list_error(None, error);
            return;
        }
    };
    if classes.is_empty() {
        println!("no services bound");
        return;
    }
    for class in &classes {
        match ipc_list_services(class) {
            Ok(services) => {
                for service in &services {
                    println!("{}:", service.path);
                    for link in &service.links {
                        println!("  -> {link}");
                    }
                    if service.links_overflow {
                        println!("  -> ... more");
                    }
                }
            }
            Err(error) => list_error(Some(class), error),
        }
    }
}

fn list_classes() {
    match ipc_list_classes() {
        Err(error) => list_error(None, error),
        Ok(classes) if classes.is_empty() => println!("no services bound"),
        Ok(classes) => {
            for class in &classes {
                println!("{class}");
            }
        }
    }
}

fn main() {
    let arguments = usrlib::args();
    if let Some(topic) = help::wants_help(&arguments) {
        println!("{}", help::render(&SPEC, topic));
        return;
    }
    let requested: &[&str] = if arguments.is_empty() {
        &[]
    } else {
        &arguments[1..]
    };
    match requested.first().copied() {
        Some("classes") if requested.len() == 1 => list_classes(),
        Some("ls") => match requested.get(1) {
            None => list_all(),
            Some(class) if requested.len() == 2 => list_class(class),
            Some(_) => println!("{}", help::usage_error(&SPEC)),
        },
        Some("tree") if requested.len() == 1 => tree(),
        _ => println!("{}", help::usage_error(&SPEC)),
    }
}
