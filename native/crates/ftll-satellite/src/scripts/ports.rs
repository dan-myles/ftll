//! The TCP ports a script's processes listen on: every process descended from its terminal's
//! shell, and the listening sockets they hold. Linux reads `/proc`; macOS asks `ps` and `lsof`,
//! each with a deadline. Nothing here runs on an async worker without one, and nothing runs
//! unless a script does.

use std::collections::{BTreeSet, HashMap};
#[cfg(not(target_os = "linux"))]
use std::time::Duration;

use ftll_protocol::repo::MAX_PORTS;

/// The longest one `ps` or `lsof` may take.
#[cfg(not(target_os = "linux"))]
const DEADLINE: Duration = Duration::from_secs(5);
/// The most processes a tree may hold before the scan stops counting.
const MAX_TREE: usize = 4096;

/// The ports `root` and its descendants listen on, lowest first, at most [`MAX_PORTS`].
pub async fn listening(root: u32) -> std::io::Result<Vec<u16>> {
    #[cfg(target_os = "linux")]
    {
        tokio::task::spawn_blocking(move || linux::listening(root))
            .await
            .map_err(std::io::Error::other)?
    }
    #[cfg(not(target_os = "linux"))]
    {
        other::listening(root).await
    }
}

/// `root` and every process below it, from `(pid, parent)` pairs.
pub fn tree(root: u32, parents: &[(u32, u32)]) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(pid, parent) in parents {
        if pid != parent {
            children.entry(parent).or_default().push(pid);
        }
    }
    let mut out = vec![root];
    let mut seen = BTreeSet::from([root]);
    let mut at = 0;
    while at < out.len() && out.len() < MAX_TREE {
        if let Some(kids) = children.get(&out[at]) {
            for &kid in kids {
                if seen.insert(kid) {
                    out.push(kid);
                }
            }
        }
        at += 1;
    }
    out
}

fn bounded(ports: BTreeSet<u16>) -> Vec<u16> {
    ports.into_iter().filter(|&p| p != 0).take(MAX_PORTS).collect()
}

/// The port of an address as `lsof -Fn` prints it: `*:8000`, `127.0.0.1:8000`, `[::1]:8000`.
pub fn lsof_port(name: &str) -> Option<u16> {
    name.rsplit_once(':')?.1.parse().ok()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    fn parents() -> Vec<(u32, u32)> {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter_map(|pid| {
                let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
                // `pid (comm) state ppid ...`; comm may hold spaces and parentheses.
                let rest = &stat[stat.rfind(')')? + 1..];
                let ppid = rest.split_whitespace().nth(1)?.parse().ok()?;
                Some((pid, ppid))
            })
            .collect()
    }

    fn sockets(pid: u32, out: &mut BTreeSet<u64>) {
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            return;
        };
        for fd in fds.filter_map(Result::ok) {
            if let Ok(target) = std::fs::read_link(fd.path())
                && let Some(inode) = target
                    .to_str()
                    .and_then(|t| t.strip_prefix("socket:["))
                    .and_then(|t| t.strip_suffix(']'))
                    .and_then(|t| t.parse().ok())
            {
                out.insert(inode);
            }
        }
    }

    pub fn listening(root: u32) -> std::io::Result<Vec<u16>> {
        let pids = tree(root, &parents());
        let mut inodes = BTreeSet::new();
        for pid in pids {
            sockets(pid, &mut inodes);
        }
        let mut ports = BTreeSet::new();
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let Ok(text) = std::fs::read_to_string(table) else {
                continue;
            };
            for line in text.lines().skip(1) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                // sl local remote st ... inode (the tenth column)
                if cols.len() < 10 || cols[3] != "0A" {
                    continue;
                }
                let Ok(inode) = cols[9].parse::<u64>() else {
                    continue;
                };
                if !inodes.contains(&inode) {
                    continue;
                }
                if let Some(port) = cols[1]
                    .rsplit_once(':')
                    .and_then(|(_, hex)| u16::from_str_radix(hex, 16).ok())
                {
                    ports.insert(port);
                }
            }
        }
        Ok(bounded(ports))
    }
}

#[cfg(not(target_os = "linux"))]
mod other {
    use super::*;

    async fn run(program: &str, args: &[String]) -> std::io::Result<Option<String>> {
        let child = tokio::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        match tokio::time::timeout(DEADLINE, child).await {
            Ok(Ok(out)) => Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned())),
            Ok(Err(error)) => Err(error),
            Err(_) => Ok(None),
        }
    }

    pub async fn listening(root: u32) -> std::io::Result<Vec<u16>> {
        let Some(table) = run("ps", &["-axo".into(), "pid=,ppid=".into()]).await? else {
            return Ok(Vec::new());
        };
        let parents: Vec<(u32, u32)> = table
            .lines()
            .filter_map(|line| {
                let mut cols = line.split_whitespace();
                Some((cols.next()?.parse().ok()?, cols.next()?.parse().ok()?))
            })
            .collect();
        let pids = tree(root, &parents);
        let list = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let args = ["-nP", "-a", "-iTCP", "-sTCP:LISTEN", "-Fn", "-p", list.as_str()].map(str::to_owned);
        // lsof exits 1 when nothing matched: its output still says so.
        let Some(found) = run("lsof", &args).await? else {
            return Ok(Vec::new());
        };
        let ports = found
            .lines()
            .filter_map(|line| line.strip_prefix('n'))
            .filter_map(lsof_port)
            .collect();
        Ok(bounded(ports))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_follows_parents_and_survives_loops() {
        let parents = [(2, 1), (3, 2), (4, 2), (5, 9), (6, 6), (1, 3)];
        let mut found = tree(2, &parents);
        found.sort();
        assert_eq!(found, [1, 2, 3, 4]);
        assert_eq!(tree(7, &parents), [7]);
    }

    #[test]
    fn lsof_names_give_their_port() {
        assert_eq!(lsof_port("*:8000"), Some(8000));
        assert_eq!(lsof_port("127.0.0.1:5173"), Some(5173));
        assert_eq!(lsof_port("[::1]:3000"), Some(3000));
        assert_eq!(lsof_port("nonsense"), None);
    }
}
