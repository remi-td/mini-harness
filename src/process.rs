//! Bounded subprocess execution for trusted local fixtures.
//! Production containment must be supplied by the execution environment.
use crate::computer::CommandOutput;
use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn drain(mut pipe: impl Read, limit: usize) -> io::Result<(String, bool)> {
    let mut buffer = [0; 8192];
    let mut kept = Vec::new();
    let mut truncated = false;
    loop {
        let n = pipe.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        let take = n.min(limit.saturating_sub(kept.len()));
        kept.extend_from_slice(&buffer[..take]);
        truncated |= take < n;
    }
    Ok((String::from_utf8_lossy(&kept).into_owned(), truncated))
}

/// Retain bounded output while continuously draining both pipes.
pub fn execute(
    command: &mut Command,
    limit: usize,
    timeout: Duration,
    cancel: &AtomicBool,
) -> io::Result<CommandOutput> {
    execute_with_input(command, limit, timeout, cancel, None)
}

pub fn execute_with_input(
    command: &mut Command,
    limit: usize,
    timeout: Duration,
    cancel: &AtomicBool,
    input: Option<&[u8]>,
) -> io::Result<CommandOutput> {
    if cancel.load(Ordering::Relaxed) || timeout.is_zero() {
        return Err(io::Error::other(
            "process cancelled or deadline elapsed before spawn",
        ));
    }
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let mut child = command.spawn()?;
    let pid = child.id();
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let started = Instant::now();
    let stdin = child.stdin.take();
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            if let (Some(mut pipe), Some(bytes)) = (stdin, input) {
                let _ = pipe.write_all(bytes);
            }
        });
        let out = scope.spawn(|| drain(stdout, limit));
        let err = scope.spawn(|| drain(stderr, limit));
        let mut interrupted = false;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if cancel.load(Ordering::Relaxed) || started.elapsed() >= timeout {
                interrupted = true;
                kill_group(pid);
                break child.wait()?;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        // Terminate leftover processes holding the pipe open.
        kill_group(pid);
        let _ = writer.join();
        let (stdout, a) = out
            .join()
            .map_err(|_| io::Error::other("stdout reader panicked"))??;
        let (stderr, b) = err
            .join()
            .map_err(|_| io::Error::other("stderr reader panicked"))??;
        Ok(CommandOutput {
            exit_code: if interrupted {
                -1
            } else {
                status.code().unwrap_or(-1)
            },
            stdout,
            stderr,
            truncated: a || b,
        })
    })
}

fn kill_group(pid: u32) {
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{pid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
