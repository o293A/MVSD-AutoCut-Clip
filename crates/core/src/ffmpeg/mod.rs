//! ffmpeg and ffprobe as external programs, always run with an argument list.

mod locate;
mod probe;
mod stream;

use std::path::Path;
use std::process::{Command, Stdio};

pub use locate::Tools;
pub use probe::probe;
pub use stream::{stream_frames, stream_lines};

/// Options to put before the `-i` of any file of the user: only real video
/// containers, read from disk. A playlist renamed `.mp4` could otherwise pull in
/// other files, or reach the network.
pub const INPUT_GUARD: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    "mov,matroska,avi",
];

/// A command with no standard input and, on Windows, no console window.
#[must_use]
pub fn command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}
