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

/// The filter giving a clip its volume; none for the sound as recorded. A louder
/// sound is kept from clipping.
#[must_use]
pub fn volume_filter(volume: f64) -> Option<String> {
    if (volume - 1.0).abs() < 1e-9 {
        None
    } else if volume > 1.0 {
        Some(format!("volume={volume},alimiter=limit=0.95"))
    } else {
        Some(format!("volume={}", volume.max(0.0)))
    }
}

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

#[cfg(test)]
mod tests {
    use super::volume_filter;

    #[test]
    fn volumes_become_filters() {
        assert_eq!(volume_filter(1.0), None);
        assert_eq!(volume_filter(0.0).as_deref(), Some("volume=0"));
        assert_eq!(volume_filter(0.5).as_deref(), Some("volume=0.5"));
        assert!(volume_filter(1.5).is_some_and(|f| f.starts_with("volume=1.5,alimiter")));
        assert_eq!(volume_filter(-3.0).as_deref(), Some("volume=0"));
    }
}
