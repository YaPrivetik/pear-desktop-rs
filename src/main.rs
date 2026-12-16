#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use pear_desktop_rs::app::window;
use pear_desktop_rs::cli::CliArgs;
use tracing_subscriber::EnvFilter;

#[cfg(windows)]
fn attach_parent_console_if_needed(args: &CliArgs) {
    if args.help || args.version || args.smoke_test || args.api_only {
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
        .unwrap_or_else(|_| EnvFilter::new("pear_desktop_rs=info,warn"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    if args.help {
        print!("{}", CliArgs::help_text());
        return;
    }
    if args.version {
        println!("pear-desktop-rs {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let code = window::run(args);
    if code != 0 {
        std::process::exit(code);
    }
}
