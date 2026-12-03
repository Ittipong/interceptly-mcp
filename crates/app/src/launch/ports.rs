//! Which programs listen on which local ports, and where they were started.
//! Uses `lsof`, found on macOS and most Linux systems; elsewhere it finds nothing.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listening {
    pub port: u16,
    pub pid: u32,
    pub program: String,
}

/// Every TCP port something listens on, lowest first.
pub fn listening() -> Vec<Listening> {
    let Ok(out) = Command::new("lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"])
        .output()
    else {
        return Vec::new();
    };
    parse_lsof(&String::from_utf8_lossy(&out.stdout))
}

pub fn on_port(port: u16) -> Option<Listening> {
    listening().into_iter().find(|l| l.port == port)
}

/// The working folder and command line of a process.
pub fn describe(pid: u32) -> (Option<PathBuf>, Option<String>) {
    let cwd = Command::new("lsof")
        .args(["-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"])
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .find_map(|l| l.strip_prefix('n').map(PathBuf::from))
        });
    let command = Command::new("ps")
        .args(["-o", "command=", "-p", &pid.to_string()])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|c| !c.is_empty());
    (cwd, command)
}

/// `lsof -F pcn` output: `p<pid>`, `c<program>`, then `n<address>` per socket.
fn parse_lsof(text: &str) -> Vec<Listening> {
    let mut found: BTreeMap<u16, Listening> = BTreeMap::new();
    let (mut pid, mut program) = (0u32, String::new());
    for line in text.lines() {
        let (tag, rest) = line.split_at(line.len().min(1));
        match tag {
            "p" => pid = rest.parse().unwrap_or(0),
            "c" => program = rest.to_owned(),
            "n" => {
                if let Some(port) = rest.rsplit(':').next().and_then(|p| p.parse().ok()) {
                    found.entry(port).or_insert_with(|| Listening {
                        port,
                        pid,
                        program: program.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    found.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsof_field_output() {
        let text = "p720\ncrapportd\nf10\nn*:49152\nf11\nn*:49152\np775\ncnode\nf33\nn127.0.0.1:3000\nf34\nn[::1]:3000\np9\ncorders\nf5\nn*:8081\n";
        assert_eq!(
            parse_lsof(text),
            [
                Listening {
                    port: 3000,
                    pid: 775,
                    program: "node".into()
                },
                Listening {
                    port: 8081,
                    pid: 9,
                    program: "orders".into()
                },
                Listening {
                    port: 49152,
                    pid: 720,
                    program: "rapportd".into()
                },
            ]
        );
    }
}
