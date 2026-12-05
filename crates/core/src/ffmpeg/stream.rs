//! Reading the output of an ffmpeg child process, with cancellation.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::cancel::CancelToken;
use crate::error::{Error, Result};

/// Frames decoded ahead of the consumer.
const QUEUE: usize = 16;
/// How often cancellation is checked while waiting for a frame.
const POLL: Duration = Duration::from_millis(25);
/// How much of the error output is kept.
const STDERR_TAIL: usize = 4096;
/// Far above any report of ffprobe.
const OUTPUT_MAX: usize = 4 * 1024 * 1024;

/// Kills and reaps the child on every way out, so that none is left behind.
struct Guard(Child);

impl Drop for Guard {
    fn drop(&mut self) {
        // Both fail harmlessly when the process has already been reaped.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs `command`, which must write raw frames of `frame_len` bytes to its
/// standard output, and calls `on_frame` for each. `source` names the input in errors.
///
/// # Errors
/// Returns an error if the program cannot start, fails, produces no frame or the
/// work is cancelled.
pub fn stream_frames(
    command: Command,
    source: &Path,
    frame_len: usize,
    cancel: &CancelToken,
    mut on_frame: impl FnMut(&[u8]),
) -> Result<()> {
    let frames = supervise(
        command,
        source,
        cancel,
        None,
        move |stdout, recycled| {
            let mut frame: Vec<u8> = recycled.unwrap_or_else(|| vec![0; frame_len]);
            // An error here is the end of the stream; the exit status tells why.
            stdout.read_exact(&mut frame).ok().map(|()| frame)
        },
        |frame| on_frame(frame),
    )?;
    if frames == 0 {
        return Err(Error::Ffmpeg {
            path: source.to_path_buf(),
            detail: "no frame decoded".into(),
        });
    }
    Ok(())
}

/// Runs `command` and calls `on_line` for each line it writes to its standard
/// output. `source` names the file concerned in errors.
///
/// # Errors
/// Returns an error if the program cannot start, fails or the work is cancelled.
pub fn stream_lines(
    command: Command,
    source: &Path,
    cancel: &CancelToken,
    mut on_line: impl FnMut(&str),
) -> Result<()> {
    supervise(
        command,
        source,
        cancel,
        None,
        |stdout, _| {
            let mut line = String::new();
            match stdout.read_line(&mut line) {
                Ok(0) | Err(_) => None,
                Ok(_) => Some(line),
            }
        },
        |line| on_line(line.trim_end()),
    )?;
    Ok(())
}

/// Runs `command` to its end, for at most `limit`, and returns what it wrote to
/// its standard output, up to `OUTPUT_MAX` bytes.
///
/// # Errors
/// Returns an error if the program cannot start, fails or takes too long.
pub(super) fn output_within(command: Command, source: &Path, limit: Duration) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    supervise(
        command,
        source,
        &CancelToken::default(),
        Some(limit),
        |stdout, _| {
            let mut chunk = vec![0; 8192];
            let read = stdout.read(&mut chunk).ok().filter(|&n| n > 0)?;
            chunk.truncate(read);
            Some(chunk)
        },
        |chunk: &Vec<u8>| {
            if output.len() < OUTPUT_MAX {
                output.extend_from_slice(chunk);
            }
        },
    )?;
    Ok(output)
}

/// Spawns `command`; `produce` reads items from its output on a thread of their
/// own, `consume` receives them here, and each item is then offered back to
/// `produce` for reuse. Returns how many were consumed.
fn supervise<T: Send>(
    mut command: Command,
    source: &Path,
    cancel: &CancelToken,
    limit: Option<Duration>,
    mut produce: impl FnMut(&mut BufReader<ChildStdout>, Option<T>) -> Option<T> + Send,
    mut consume: impl FnMut(&T),
) -> Result<usize> {
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let program = Path::new(command.get_program()).to_path_buf();
    let failure = |detail: String| Error::Ffmpeg {
        path: source.to_path_buf(),
        detail,
    };
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = Guard(command.spawn().map_err(|source| Error::Spawn {
        program: program.clone(),
        source,
    })?);
    let (Some(stdout), Some(mut stderr)) = (child.0.stdout.take(), child.0.stderr.take()) else {
        return Err(failure("no output pipe".into()));
    };

    thread::scope(|scope| {
        // Drained continuously: a full error pipe would block the child.
        let errors = scope.spawn(move || {
            let mut tail = Vec::new();
            let mut chunk = [0_u8; 1024];
            while let Ok(read @ 1..) = stderr.read(&mut chunk) {
                tail.extend_from_slice(&chunk[..read]);
                let excess = tail.len().saturating_sub(STDERR_TAIL);
                tail.drain(..excess);
            }
            String::from_utf8_lossy(&tail).trim().to_owned()
        });
        let (full_tx, full_rx) = mpsc::sync_channel::<T>(QUEUE);
        let (empty_tx, empty_rx) = mpsc::channel::<T>();
        scope.spawn(move || {
            let mut stdout = BufReader::new(stdout);
            while let Some(item) = produce(&mut stdout, empty_rx.try_recv().ok()) {
                if full_tx.send(item).is_err() {
                    break;
                }
            }
        });

        let mut items = 0_usize;
        let began = Instant::now();
        let stopped = loop {
            if cancel.is_cancelled() {
                break Some(Error::Cancelled);
            }
            if limit.is_some_and(|limit| began.elapsed() >= limit) {
                break Some(failure("took too long".into()));
            }
            match full_rx.recv_timeout(POLL) {
                Ok(item) => {
                    consume(&item);
                    items += 1;
                    // The reader may be gone already; the item is then dropped.
                    let _ = empty_tx.send(item);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break None,
            }
        };
        // Unblocks the reader before the scope joins it.
        drop(full_rx);
        if let Some(why) = stopped {
            // Closes both pipes, which ends both helper threads.
            let _ = child.0.kill();
            return Err(why);
        }
        let status = child.0.wait().map_err(|source| Error::Spawn {
            program: program.clone(),
            source,
        })?;
        let detail = errors.join().unwrap_or_default();
        if !status.success() {
            return Err(failure(format!("{status}: {detail}")));
        }
        Ok(items)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffmpeg::{Tools, command};

    #[test]
    fn a_program_that_never_ends_is_stopped() {
        let tools = Tools::locate(None).unwrap();
        let mut endless = command(&tools.ffmpeg);
        endless.args(["-v", "error", "-re", "-f", "lavfi", "-i", "testsrc2"]);
        endless.args(["-f", "null", "-"]);
        let began = Instant::now();
        let result = output_within(endless, Path::new("x"), Duration::from_millis(300));
        assert!(matches!(result, Err(Error::Ffmpeg { .. })), "{result:?}");
        assert!(began.elapsed() < Duration::from_secs(5));
    }
}
