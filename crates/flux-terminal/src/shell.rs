//! Untrusted, per-session shell metadata from the existing VT parser.
//! No command text is collected here and no marker is an authorization.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MAX_CWD_BYTES: usize = 4096;
const MAX_RECENT: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandBlock {
    pub cwd: Option<PathBuf>,
    pub elapsed: Duration,
    pub exit_code: Option<u8>,
}

/// Snapshot of optional and untrusted shell integration metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellSnapshot {
    pub cwd: Option<PathBuf>,
    pub at_prompt: bool,
    pub running: bool,
    pub recent: Vec<CommandBlock>,
}

/// Allocation-free summary; none of these hints may authorize an action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShellSummary {
    pub running: bool,
    pub at_prompt: bool,
    pub last: Option<(Duration, Option<u8>)>,
}

#[derive(Default)]
pub(crate) struct ShellTracker {
    cwd: Option<PathBuf>,
    phase: Phase,
    recent: VecDeque<CommandBlock>,
}

#[derive(Default)]
enum Phase {
    #[default]
    Unknown,
    PromptStart,
    Prompt,
    Command {
        started: Instant,
        cwd: Option<PathBuf>,
    },
}

impl ShellTracker {
    pub(crate) fn apply(&mut self, parts: &[Vec<u8>], now: Instant) {
        let mut fields = parts.iter().map(Vec::as_slice);
        match (fields.next(), fields.next(), fields.next(), fields.next()) {
            (Some(b"7"), Some(uri), None, None) => self.cwd = local_cwd(uri),
            (Some(b"133"), Some(b"A"), None, None) => self.phase = Phase::PromptStart,
            (Some(b"133"), Some(b"B"), None, None) if matches!(self.phase, Phase::PromptStart) => {
                self.phase = Phase::Prompt;
            }
            (Some(b"133"), Some(b"C"), None, None) if matches!(self.phase, Phase::Prompt) => {
                self.phase = Phase::Command {
                    started: now,
                    cwd: self.cwd.clone(),
                };
            }
            (Some(b"133"), Some(b"D"), status, None) => {
                let code = match status {
                    None => None,
                    Some(code) => match std::str::from_utf8(code)
                        .ok()
                        .and_then(|code| code.parse().ok())
                    {
                        Some(code) => Some(code),
                        None => return,
                    },
                };
                if let Phase::Command { started, cwd } = std::mem::take(&mut self.phase) {
                    if self.recent.len() == MAX_RECENT {
                        self.recent.pop_front();
                    }
                    self.recent.push_back(CommandBlock {
                        cwd,
                        elapsed: now.saturating_duration_since(started),
                        exit_code: code,
                    });
                }
            }
            _ => {}
        }
    }

    pub(crate) fn summary(&self) -> ShellSummary {
        ShellSummary {
            running: matches!(self.phase, Phase::Command { .. }),
            at_prompt: matches!(self.phase, Phase::Prompt),
            last: self
                .recent
                .back()
                .map(|block| (block.elapsed, block.exit_code)),
        }
    }

    pub(crate) fn snapshot(&self) -> ShellSnapshot {
        ShellSnapshot {
            cwd: self.cwd.clone(),
            at_prompt: matches!(self.phase, Phase::Prompt),
            running: matches!(self.phase, Phase::Command { .. }),
            recent: self.recent.iter().cloned().collect(),
        }
    }
}

// Recognize empty authority or localhost only. A path from a recognized
// authority is still only a hint, not a filesystem permission or cwd proof.
fn local_cwd(uri: &[u8]) -> Option<PathBuf> {
    if uri.len() > MAX_CWD_BYTES {
        return None;
    }
    let rest = uri.strip_prefix(b"file://")?;
    let slash = rest.iter().position(|&b| b == b'/')?;
    if !rest[..slash].is_empty() && !rest[..slash].eq_ignore_ascii_case(b"localhost") {
        return None;
    }
    let mut bytes = rest[slash..].iter().copied();
    let mut decoded = Vec::with_capacity(rest.len() - slash);
    while let Some(mut byte) = bytes.next() {
        if byte == b'%' {
            let hi = (bytes.next()? as char).to_digit(16)?;
            let lo = (bytes.next()? as char).to_digit(16)?;
            byte = (hi * 16 + lo) as u8;
        } else if matches!(byte, b'#' | b'?') {
            return None;
        }
        if byte < b' ' || byte == 0x7f {
            return None;
        }
        decoded.push(byte);
    }
    let path = String::from_utf8(decoded).ok()?;
    if path.chars().any(|c| c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')) {
        return None;
    }
    Some(path.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(value: &str) -> Vec<Vec<u8>> {
        value
            .split(';')
            .map(|value| value.as_bytes().to_vec())
            .collect()
    }

    #[test]
    fn cwd_is_local_bounded_and_percent_decoded() {
        assert_eq!(
            local_cwd(b"file://localhost/tmp/a%20%c3%b1"),
            Some("/tmp/a ñ".into())
        );
        for path in [
            b"file://remote/tmp".as_slice(),
            b"file:///tmp/%1b",
            b"file:///tmp/%",
            b"file:///tmp?query",
        ] {
            assert_eq!(local_cwd(path), None);
        }
        assert_eq!(local_cwd(&vec![b'a'; MAX_CWD_BYTES + 1]), None);
    }

    #[test]
    fn blocks_require_ordered_markers_and_history_is_bounded() {
        let start = Instant::now();
        let mut tracker = ShellTracker::default();
        tracker.apply(&marks("133;C"), start);
        tracker.apply(&marks("133;D;1"), start);
        assert!(tracker.snapshot().recent.is_empty());
        for _ in 0..MAX_RECENT + 4 {
            for marker in ["133;A", "7;file:///tmp", "133;B", "133;C"] {
                tracker.apply(&marks(marker), start);
            }
            assert!(tracker.snapshot().running);
            tracker.apply(&marks("133;D;7"), start + Duration::from_millis(6));
        }
        let snapshot = tracker.snapshot();
        assert_eq!(snapshot.recent.len(), MAX_RECENT);
        assert_eq!(snapshot.recent[0].exit_code, Some(7));
        assert_eq!(snapshot.recent[0].elapsed, Duration::from_millis(6));
        assert_eq!(snapshot.recent[0].cwd, Some("/tmp".into()));
        tracker.apply(&marks("7;file://remote/tmp"), start);
        assert_eq!(tracker.snapshot().cwd, None);
    }
}
