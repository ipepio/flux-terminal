# Upstream terminal sources used by Flux

These are the published crate sources, with local integration patches. The
upstream license files are in each directory; Flux does not relicense them.
Cargo's workspace patch table uses these directories without fetching a fork.

| Crate | Upstream tarball SHA-256 | License |
| --- | --- | --- |
| `alacritty_terminal 0.26.0` | `bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59` | Apache-2.0 |
| `vte 0.15.0` | `a5924018406ce0063cd67f8e008104968b74b563ee1b85dde3ed1f7cb87d3dbd` | Apache-2.0 OR MIT; `src/ansi.rs` is Apache-2.0 |

- VTE: an opt-in observer receives OSC 7 and 133 from the existing parser,
  only on BEL or a complete, adjacent `ESC \\`. The observer copy is capped
  at 16 KiB; the upstream raw OSC buffer is unchanged and remains unbounded.
  The raw grid, cursor, input processing and other OSCs retain their original
  dispatch. The observer uses safe borrowed slices, not a second parser.
- Alacritty: an opt-in listener receives bounded fields without raw debug
  logging. Disabled listeners do not allocate shell events. No PTY writer,
  process launch, live cwd mutation, or clipboard behavior is added by this
  patch.
- Alacritty (macOS): `tty::new_in_directory` uses `fchdir` in the child for
  splits with a verified directory descriptor. See [ADR 0003](../docs/adr/0003-input-macos.md).
- Only buildable library source and provenance/license files are kept here.
  The upstream reference corpus, examples, and their manifest stanzas are
  omitted. This is not a pass of upstream's reference tests.

Remove these patches when a maintained upstream API can observe the same
metadata without replaying the input stream. Recheck VT regressions and the
size limit whenever updating a crate. OSC metadata is never trusted for
filesystem permissions, command execution, or agent authorization.
