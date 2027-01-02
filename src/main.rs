#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use ripepear::app::window;
use ripepear::cli::CliArgs;
use tracing_subscriber::EnvFilter;

#[cfg(windows)]
fn attach_parent_console_if_needed(args: &CliArgs) {
    if args.help || args.version || args.smoke_test || args.api_only || args.mcp_stdio {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn main() {
    let args = match CliArgs::parse_from_os(std::env::args_os()) {
        Ok(a) => a,
        Err(e) => {
            #[cfg(windows)]
            unsafe {
                let _ = windows::Win32::System::Console::AttachConsole(
                    windows::Win32::System::Console::ATTACH_PARENT_PROCESS,
                );
            }
            eprintln!("Error: {e}\n{}", CliArgs::help_text());
            std::process::exit(2);
        }
    };

    #[cfg(windows)]
    attach_parent_console_if_needed(&args);

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("ripepear=info,warn"));
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(filter)
        .try_init();

    if args.help {
        print!("{}", CliArgs::help_text());
        return;
    }
    if args.version {
        println!("ripepear {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if args.mcp_stdio {
        let store = match &args.config_dir {
            Some(dir) => ripepear::config::ConfigStore::load_readonly_from_dir(dir),
            None => ripepear::config::ConfigStore::load_default_readonly(),
        };
        let code = ripepear::plugins::mcp_server::run_stdio_bridge(
            &store,
            args.mcp_url.as_deref(),
            args.mcp_token.as_deref(),
        );
        if code != 0 {
            std::process::exit(code);
        }
        return;
    }

    let code = window::run(args);
    if code != 0 {
        std::process::exit(code);
    }
}
