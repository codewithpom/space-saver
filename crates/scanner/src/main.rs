//! The admin helper: `space-saver-helper --pipe NAME [--sid SID] [--parent PID]`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use scanner::helper::{ServeOptions, serve};
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(options) = parse(std::env::args_os().skip(1)) else {
        eprintln!("usage: space-saver-helper --pipe NAME [--sid SID] [--parent PID]");
        return ExitCode::from(2);
    };
    match serve(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("space-saver-helper: {e}");
            ExitCode::FAILURE
        }
    }
}

fn parse(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<ServeOptions> {
    let (mut pipe, mut client_sid, mut parent_pid) = (None, None, None);
    while let Some(flag) = args.next() {
        let value = args.next()?.into_string().ok()?;
        match flag.to_str()? {
            "--pipe" => pipe = Some(value),
            "--sid" => client_sid = Some(value),
            "--parent" => parent_pid = Some(value.parse().ok()?),
            _ => return None,
        }
    }
    Some(ServeOptions { pipe: pipe?, client_sid, parent_pid })
}
