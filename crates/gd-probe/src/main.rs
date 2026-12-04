//! Sandbox probe used by the "Test" feature.
//!
//! * `gd-probe install …` runs inside the Sandboxie box and performs the real installation
//!   procedure, then launches the detected main executable.
//! * `gd-probe monitor …` runs elevated outside the box and records ETW events of the
//!   boxed processes.

fn main() {
    let command = std::env::args().nth(1).unwrap_or_default();
    match command.as_str() {
        "--version" | "-V" => println!("gd-probe {}", env!("CARGO_PKG_VERSION")),
        _ => {
            eprintln!("usage: gd-probe <install|monitor> [options]");
            std::process::exit(2);
        }
    }
}
