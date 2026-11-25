#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.get(1).map(String::as_str) == Some("--validate-brawlback-launch-request") {
        if let Err(error) = brawlback_client_lib::initialize_command_line_bundle() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        let result = match (arguments.get(2), arguments.len()) {
            (Some(input), 3) => brawlback_client_lib::validate_managed_launch_request_file(
                std::path::Path::new(input),
            ),
            _ => Err(
                "Usage: brawlback-client --validate-brawlback-launch-request <request.json>".into(),
            ),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.get(1).map(String::as_str) == Some("--build-brawlback-ticket") {
        if let Err(error) = brawlback_client_lib::initialize_command_line_bundle() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        let result = match (arguments.get(2), arguments.get(3)) {
            (Some(input), Some(output)) if arguments.len() == 4 => {
                brawlback_client_lib::build_managed_ticket_file(
                    std::path::Path::new(input),
                    std::path::Path::new(output),
                )
            }
            _ => Err(
                "Usage: brawlback-client --build-brawlback-ticket <request.json> <ticket.json>"
                    .into(),
            ),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.get(1).map(String::as_str) == Some("--build-brawlback-ticket-from-launch-request")
    {
        if let Err(error) = brawlback_client_lib::initialize_command_line_bundle() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        let result = match (arguments.get(2), arguments.get(3)) {
            (Some(input), Some(output)) if arguments.len() == 4 => {
                brawlback_client_lib::build_managed_ticket_from_launch_request_file(
                    std::path::Path::new(input),
                    std::path::Path::new(output),
                )
            }
            _ => Err(
                "Usage: brawlback-client --build-brawlback-ticket-from-launch-request <request.json> <ticket.json>"
                    .into(),
            ),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if arguments.get(1).map(String::as_str) == Some("--run-peer-ping") {
        let result = match (arguments.get(2), arguments.get(3)) {
            (Some(input), Some(output)) if arguments.len() == 4 => {
                brawlback_client_lib::run_peer_ping_request_file(
                    std::path::Path::new(input),
                    std::path::Path::new(output),
                )
            }
            _ => Err("Usage: brawlback-client --run-peer-ping <request.json> <result.json>".into()),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    brawlback_client_lib::run();
}
