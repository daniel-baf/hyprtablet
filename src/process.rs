//! Runs an external command with a timeout, collecting its stdout and stderr.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// What a finished command printed and whether it exited successfully.
#[derive(Debug)]
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    /// stderr, else stdout, else `fallback`: the message to show when the command failed.
    pub fn failure_message<'a>(&'a self, fallback: &'a str) -> &'a str {
        let (e, o) = (self.stderr.trim(), self.stdout.trim());
        if !e.is_empty() {
            e
        } else if !o.is_empty() {
            o
        } else {
            fallback
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum RunError {
    /// The program is not in PATH.
    NotFound,
    /// The program was killed after running longer than the timeout.
    TimedOut,
    Io(String),
}

pub fn run_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<Output, RunError> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                RunError::NotFound
            } else {
                RunError::Io(e.to_string())
            }
        })?;
    let read = |mut pipe: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut buf = String::new();
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
    };
    let out = read(Box::new(child.stdout.take().expect("piped stdout")));
    let errp = read(Box::new(child.stderr.take().expect("piped stderr")));

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunError::TimedOut);
            }
            Ok(None) => thread::sleep(Duration::from_millis(5)),
            Err(e) => return Err(RunError::Io(e.to_string())),
        }
    };
    Ok(Output {
        success: status.success(),
        stdout: out.join().unwrap_or_default(),
        stderr: errp.join().unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(5);

    #[test]
    fn collects_output_and_exit_status() {
        let out = run_with_timeout("sh", &["-c", "echo out; echo err >&2; exit 3"], LONG).unwrap();
        assert!(!out.success);
        assert_eq!(out.stdout, "out\n");
        assert_eq!(out.stderr, "err\n");
        assert_eq!(out.failure_message("fallback"), "err");
    }

    #[test]
    fn failure_message_falls_back_to_stdout_then_default() {
        let out = run_with_timeout("sh", &["-c", "echo only-out; exit 1"], LONG).unwrap();
        assert_eq!(out.failure_message("fallback"), "only-out");
        let out = run_with_timeout("sh", &["-c", "exit 1"], LONG).unwrap();
        assert_eq!(out.failure_message("fallback"), "fallback");
    }

    #[test]
    fn reports_missing_program() {
        let e = run_with_timeout("hyprtablet-no-such-program", &[], LONG).unwrap_err();
        assert_eq!(e, RunError::NotFound);
    }

    #[test]
    fn kills_commands_that_exceed_the_timeout() {
        let start = Instant::now();
        let e = run_with_timeout("sleep", &["5"], Duration::from_millis(50)).unwrap_err();
        assert_eq!(e, RunError::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
