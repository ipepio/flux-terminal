//! Inert proposal data. Validation and display are not authorization to apply
//! a patch, resolve a path, or run a command.

use std::fmt::Write as _;

pub const MAX_PATCH_BYTES: usize = 64 * 1024;
pub const MAX_COMMAND_ARGS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalError {
    InvalidPath,
    TooLarge,
    EmptyChange,
    FileChanged,
    InvalidCommand,
}

pub struct PatchProposal {
    relative_path: String,
    diff_preview: String,
    original_digest: [u8; 32],
    proposed_bytes: Vec<u8>,
}

impl PatchProposal {
    pub fn new(
        relative_path: String,
        original: &[u8],
        proposed: Vec<u8>,
    ) -> Result<Self, ProposalError> {
        if relative_path.is_empty()
            || relative_path.starts_with('/')
            || relative_path.contains("..")
            || relative_path.chars().any(char::is_control)
        {
            return Err(ProposalError::InvalidPath);
        }
        if original.len() > MAX_PATCH_BYTES || proposed.len() > MAX_PATCH_BYTES {
            return Err(ProposalError::TooLarge);
        }
        if original == proposed {
            return Err(ProposalError::EmptyChange);
        }
        Ok(Self {
            diff_preview: unified_preview(&relative_path, original, &proposed),
            relative_path,
            original_digest: sha256(original),
            proposed_bytes: proposed,
        })
    }

    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    pub fn diff_preview(&self) -> &str {
        &self.diff_preview
    }

    pub fn original_digest(&self) -> [u8; 32] {
        self.original_digest
    }

    pub fn proposed_bytes(&self) -> &[u8] {
        &self.proposed_bytes
    }

    pub fn verify_unchanged(&self, current_disk_bytes: &[u8]) -> Result<(), ProposalError> {
        if current_disk_bytes.len() > MAX_PATCH_BYTES
            || sha256(current_disk_bytes) != self.original_digest
        {
            return Err(ProposalError::FileChanged);
        }
        Ok(())
    }
}

pub struct CommandProposal {
    program: String,
    args: Vec<String>,
    cwd: String,
    timeout_secs: u16,
}

impl CommandProposal {
    pub fn new(
        program: String,
        args: Vec<String>,
        cwd: String,
        timeout_secs: u16,
    ) -> Result<Self, ProposalError> {
        let basename = program.rsplit('/').next().unwrap_or_default();
        let shell = matches!(basename, "sh" | "bash" | "zsh" | "fish" | "dash");
        if basename.is_empty()
            || program.chars().any(|c| c.is_control() || c.is_whitespace())
            || !cwd.starts_with('/')
            || cwd.chars().any(char::is_control)
            || args.len() > MAX_COMMAND_ARGS
            || args.iter().any(|arg| {
                arg.chars().any(char::is_control)
                    || (shell
                        && (arg == "--command"
                            || arg.starts_with("--command=")
                            || arg.strip_prefix('-').is_some_and(|flags| {
                                !flags.starts_with('-') && flags.contains('c')
                            })))
            })
            || !(1..=60).contains(&timeout_secs)
        {
            return Err(ProposalError::InvalidCommand);
        }
        Ok(Self {
            program,
            args,
            cwd,
            timeout_secs,
        })
    }

    pub fn program(&self) -> &str {
        &self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    pub fn timeout_secs(&self) -> u16 {
        self.timeout_secs
    }

    /// Quoted argument boundaries, not shell syntax. Include the remaining
    /// execution parameters so callers can display the whole proposal.
    pub fn display_command(&self) -> String {
        format!(
            "program={:?} args={:?} cwd={:?} timeout={}s",
            self.program, self.args, self.cwd, self.timeout_secs
        )
    }
}

/// One unified hunk spanning the changes, trimming shared outer lines to
/// three lines of context. Linear even for completely different files. This
/// is a display preview, not a patch to apply: unsafe display bytes are escaped.
fn unified_preview(path: &str, original: &[u8], proposed: &[u8]) -> String {
    let old: Vec<_> = original.split_inclusive(|&b| b == b'\n').collect();
    let new: Vec<_> = proposed.split_inclusive(|&b| b == b'\n').collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let start = prefix.saturating_sub(3);
    let old_end = old.len() - suffix;
    let new_end = new.len() - suffix;
    let context = suffix.min(3);
    let old_count = old_end + context - start;
    let new_count = new_end + context - start;
    let mut label = String::new();
    escape_preview(&mut label, path.as_bytes());
    let mut out = format!(
        "--- a/{label}\n+++ b/{label}\n@@ -{},{old_count} +{},{new_count} @@\n",
        start + usize::from(old_count != 0),
        start + usize::from(new_count != 0)
    );
    for (marker, lines) in [
        (' ', &old[start..prefix]),
        ('-', &old[prefix..old_end]),
        ('+', &new[prefix..new_end]),
        (' ', &old[old_end..old_end + context]),
    ] {
        for line in lines {
            out.push(marker);
            let terminated = line.last() == Some(&b'\n');
            escape_preview(&mut out, &line[..line.len() - usize::from(terminated)]);
            out.push('\n');
            if !terminated {
                out.push_str("\\ No newline at end of file\n");
            }
        }
    }
    out
}

fn escape_preview(out: &mut String, bytes: &[u8]) {
    for chunk in bytes.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c == '\\' {
                out.push_str("\\\\");
            } else if c.is_control()
                || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                out.extend(c.escape_unicode());
            } else {
                out.push(c);
            }
        }
        for b in chunk.invalid() {
            write!(out, "\\x{b:02x}").expect("writing to String cannot fail");
        }
    }
}

// SHA-256 (FIPS 180-4): big-endian padding, message schedule and compression.
fn sha256(bytes: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let (blocks, tail) = bytes.as_chunks::<64>();
    let mut padding = [0; 128];
    let pad_len = if tail.len() < 56 { 64 } else { 128 };
    padding[..tail.len()].copy_from_slice(tail);
    padding[tail.len()] = 0x80;
    padding[pad_len - 8..pad_len].copy_from_slice(&((bytes.len() as u64) * 8).to_be_bytes());
    let (pad_blocks, _) = padding[..pad_len].as_chunks::<64>();
    for block in blocks.iter().chain(pad_blocks.iter()) {
        let mut w = [0u32; 64];
        for (word, chunk) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let x = w[i - 15];
            let y = w[i - 2];
            let s0 = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
            let s1 = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for (word, k) in w.into_iter().zip(K) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k)
                .wrapping_add(word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            (a, b, c, d, e, f, g, h) = (
                t1.wrapping_add(s0.wrapping_add(maj)),
                a,
                b,
                c,
                d.wrapping_add(t1),
                e,
                f,
                g,
            );
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut digest = [0; 32];
    for (out, word) in digest.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *out = word.to_be_bytes();
    }
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_standard_vectors() {
        let hex = |bytes| {
            sha256(bytes).iter().fold(String::new(), |mut out, b| {
                write!(out, "{b:02x}").unwrap();
                out
            })
        };
        assert_eq!(
            hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            hex(&vec![b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    #[test]
    fn patch_diff_and_staleness() {
        let patch = PatchProposal::new(
            "src/a".into(),
            b"same\nold\nend\n",
            b"same\nnew\nend\n".to_vec(),
        )
        .unwrap();
        assert_eq!(patch.relative_path(), "src/a");
        assert_eq!(patch.proposed_bytes(), b"same\nnew\nend\n");
        assert_eq!(
            patch.diff_preview(),
            "--- a/src/a\n+++ b/src/a\n@@ -1,3 +1,3 @@\n same\n-old\n+new\n end\n"
        );
        assert_eq!(patch.original_digest(), sha256(b"same\nold\nend\n"));
        assert_eq!(patch.verify_unchanged(b"same\nold\nend\n"), Ok(()));
        assert_eq!(
            patch.verify_unchanged(b"same\nOLD\nend\n"),
            Err(ProposalError::FileChanged)
        );
    }

    #[test]
    fn patch_preview_handles_empty_binary_and_unterminated_lines() {
        let patch = PatchProposal::new("a".into(), b"", b"new\x1b\xff".to_vec()).unwrap();
        assert_eq!(
            patch.diff_preview(),
            "--- a/a\n+++ b/a\n@@ -0,0 +1,1 @@\n+new\\u{1b}\\xff\n\\ No newline at end of file\n"
        );
    }

    #[test]
    fn rejects_invalid_patches() {
        for path in ["", "../a", "dir/../a", "/etc/a", "a\0b", "a\nb"] {
            assert_eq!(
                PatchProposal::new(path.into(), b"", vec![1]).err(),
                Some(ProposalError::InvalidPath)
            );
        }
        assert_eq!(
            PatchProposal::new("a".into(), b"same", b"same".to_vec()).err(),
            Some(ProposalError::EmptyChange)
        );
        assert_eq!(
            PatchProposal::new("a".into(), b"", vec![0; MAX_PATCH_BYTES + 1]).err(),
            Some(ProposalError::TooLarge)
        );
    }

    #[test]
    fn command_is_literal_data() {
        let command = CommandProposal::new(
            "tool".into(),
            vec!["a b".into(), "\"".into(), "".into()],
            "/tmp/work".into(),
            5,
        )
        .unwrap();
        assert_eq!(command.program(), "tool");
        assert_eq!(command.args(), ["a b", "\"", ""]);
        assert_eq!(command.cwd(), "/tmp/work");
        assert_eq!(command.timeout_secs(), 5);
        assert_eq!(
            command.display_command(),
            r#"program="tool" args=["a b", "\"", ""] cwd="/tmp/work" timeout=5s"#
        );
    }

    #[test]
    fn rejects_invalid_commands() {
        for (program, arg, cwd, timeout) in [
            ("sh", "-c", "/tmp", 5),
            ("/bin/bash", "-lc", "/tmp", 5),
            ("fish", "--command=x", "/tmp", 5),
            ("tool", "ok\n", "/tmp", 5),
            ("tool", "\0", "/tmp", 5),
            ("two words", "x", "/tmp", 5),
            ("tool", "x", "rel", 5),
            ("tool", "x", "/tmp\0", 5),
            ("tool", "x", "/tmp", 0),
        ] {
            assert_eq!(
                CommandProposal::new(program.into(), vec![arg.into()], cwd.into(), timeout).err(),
                Some(ProposalError::InvalidCommand)
            );
        }
        assert_eq!(
            CommandProposal::new(
                "tool".into(),
                vec!["x".into(); MAX_COMMAND_ARGS + 1],
                "/tmp".into(),
                5
            )
            .err(),
            Some(ProposalError::InvalidCommand)
        );
    }
}
