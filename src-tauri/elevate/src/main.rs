//! `werkterm-elevate`: runs one shell for one Werkterm tab with administrator rights.
//!
//! Werkterm starts it through UAC (`runas`). It ends together with the shell, when Werkterm
//! closes the pipe, or when the Werkterm process ends; the shell and all its children sit
//! in a job object that is killed when the helper's handle closes.
// GUI subsystem: no console window of its own; the shell gets a pseudo console.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod helper;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    helper::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("werkterm-elevate is only used on Windows");
    std::process::ExitCode::from(werkterm_elevate::protocol::exit_code::USAGE)
}
