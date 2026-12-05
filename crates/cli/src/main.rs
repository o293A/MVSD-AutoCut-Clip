//! Headless interface. Exit codes: 0 success, 1 usage error, 2 ffmpeg not found,
//! 3 analysis failure, 4 export failure.

#![forbid(unsafe_code)]

mod args;
mod commands;
mod report;

use std::process::ExitCode;

use clap::Parser;
use mvsd_autocut_core::cancel::CancelToken;
use mvsd_autocut_core::ffmpeg::Tools;

const USAGE_ERROR: u8 = 1;
const NO_FFMPEG: u8 = 2;
const ANALYSIS_FAILED: u8 = 3;
const EXPORT_FAILED: u8 = 4;

fn main() -> ExitCode {
    let cli = match args::Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            // Nothing useful can be done if the terminal refuses the message.
            let _ = error.print();
            let code = if error.use_stderr() { USAGE_ERROR } else { 0 };
            return ExitCode::from(code);
        }
    };
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    let cancel = CancelToken::default();
    let on_interrupt = cancel.clone();
    // Cancelling stops the ffmpeg processes and removes temporary files.
    if let Err(error) = ctrlc::set_handler(move || on_interrupt.cancel()) {
        tracing::warn!(%error, "Ctrl+C will not clean up");
    }
    let tools = match Tools::locate(cli.ffmpeg.as_deref()) {
        Ok(tools) => tools,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(NO_FFMPEG);
        }
    };
    match commands::run(&cli.command, &tools, &cancel) {
        Ok(code) => ExitCode::from(code),
        Err(failure) => {
            eprintln!("error: {:#}", failure.error);
            ExitCode::from(failure.code)
        }
    }
}
