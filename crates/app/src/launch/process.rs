//! Commands the app runs for the assistant, with their output kept for reading.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
#[cfg(unix)]
use std::time::Duration;
use std::time::SystemTime;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

const KEPT_LINES: usize = 2000;
const LINE_LIMIT: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Running,
    Exited(Option<i32>),
    Stopped,
}

/// A setting that was pointed at a route.
#[derive(Debug, Clone)]
pub struct Routed {
    pub var: String,
    pub was: String,
    pub now: String,
    /// The service it leads to, by name when known.
    pub to: String,
}

pub struct Process {
    pub id: u32,
    pub name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub pid: u32,
    pub started: SystemTime,
    /// The port the service itself listens on, when known.
    pub port: Option<u16>,
    pub routed: Vec<Routed>,
    output: Mutex<VecDeque<String>>,
    state: Mutex<State>,
}

impl Process {
    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    /// The last `n` lines of output (stdout and stderr together).
    pub fn tail(&self, n: usize) -> Vec<String> {
        let out = lock(&self.output);
        out.iter()
            .skip(out.len().saturating_sub(n))
            .cloned()
            .collect()
    }

    fn push(&self, line: String) {
        let mut out = lock(&self.output);
        if out.len() == KEPT_LINES {
            out.pop_front();
        }
        let line = if line.len() > LINE_LIMIT {
            let mut cut = LINE_LIMIT;
            while !line.is_char_boundary(cut) {
                cut -= 1;
            }
            format!("{}…", &line[..cut])
        } else {
            line
        };
        out.push_back(line);
    }

    /// Ends the command and everything it started; true if it was running.
    pub fn stop(&self) -> bool {
        if self.state() != State::Running {
            return false;
        }
        *lock(&self.state) = State::Stopped;
        kill_tree(self.pid);
        true
    }
}

pub struct Spec<'a> {
    pub id: u32,
    pub name: String,
    pub command: String,
    pub cwd: &'a Path,
    pub env: Vec<(String, String)>,
    pub port: Option<u16>,
    pub routed: Vec<Routed>,
}

/// Starts `spec.command` in the user's login shell (so PATH has what their
/// terminal has), in its own process group so it can be stopped with its children.
pub fn spawn(spec: Spec<'_>) -> Result<Arc<Process>, String> {
    let mut cmd = shell(&spec.command);
    cmd.current_dir(spec.cwd)
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start `{}`: {e}", spec.command))?;
    let pid = child.id().ok_or("the command ended before it started")?;
    let process = Arc::new(Process {
        id: spec.id,
        name: spec.name,
        command: spec.command,
        cwd: spec.cwd.to_path_buf(),
        pid,
        started: SystemTime::now(),
        port: spec.port,
        routed: spec.routed,
        output: Mutex::new(VecDeque::new()),
        state: Mutex::new(State::Running),
    });
    if let Some(out) = child.stdout.take() {
        read_lines(out, process.clone());
    }
    if let Some(err) = child.stderr.take() {
        read_lines(err, process.clone());
    }
    let watched = process.clone();
    tokio::spawn(async move {
        let status = child.wait().await.ok();
        let mut state = lock(&watched.state);
        if *state == State::Running {
            *state = State::Exited(status.and_then(|s| s.code()));
        }
    });
    Ok(process)
}

fn read_lines(stream: impl AsyncRead + Unpin + Send + 'static, p: Arc<Process>) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            p.push(line);
        }
    });
}

#[cfg(unix)]
fn shell(command: &str) -> tokio::process::Command {
    let sh = std::env::var("SHELL")
        .ok()
        .filter(|s| s.starts_with('/'))
        .unwrap_or_else(|| "/bin/sh".into());
    let mut cmd = tokio::process::Command::new(sh);
    cmd.arg("-l").arg("-c").arg(command);
    cmd
}

#[cfg(windows)]
fn shell(command: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("cmd");
    cmd.arg("/C").arg(command);
    cmd
}

/// Asks a process group to end, and forces it a few seconds later.
#[cfg(unix)]
pub fn kill_tree(pid: u32) {
    let group = -(pid as libc::pid_t);
    unsafe {
        libc::kill(group, libc::SIGTERM);
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        unsafe {
            libc::kill(group, libc::SIGKILL);
        }
    });
}

#[cfg(windows)]
pub fn kill_tree(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output();
}

/// Ends a process that is not ours (one listening on a port the assistant wants
/// to reuse): politely, then by force.
#[cfg(unix)]
pub fn kill_pid(pid: u32) {
    let pid = pid as libc::pid_t;
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if unsafe { libc::kill(pid, 0) } != 0 {
            return;
        }
    }
    unsafe {
        libc::kill(pid, libc::SIGKILL);
    }
}

#[cfg(windows)]
pub fn kill_pid(pid: u32) {
    kill_tree(pid);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn output_is_kept_and_stop_ends_the_whole_group() {
        let dir = tempfile::tempdir().unwrap();
        let p = spawn(Spec {
            id: 1,
            name: "t".into(),
            command: "echo started $GREETING; sleep 30 & wait".into(),
            cwd: dir.path(),
            env: vec![("GREETING".into(), "hello".into())],
            port: None,
            routed: vec![],
        })
        .unwrap();
        for _ in 0..50 {
            if !p.tail(5).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(p.tail(5).iter().any(|l| l.contains("started hello")));
        assert!(p.stop());
        assert_eq!(p.state(), State::Stopped);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_ne!(
            unsafe { libc::kill(-(p.pid as libc::pid_t), 0) },
            0,
            "the shell and its sleep are gone"
        );
    }

    #[tokio::test]
    async fn exit_codes_are_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let p = spawn(Spec {
            id: 2,
            name: "t".into(),
            command: "exit 3".into(),
            cwd: dir.path(),
            env: vec![],
            port: None,
            routed: vec![],
        })
        .unwrap();
        for _ in 0..50 {
            if p.state() != State::Running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(p.state(), State::Exited(Some(3)));
    }
}
