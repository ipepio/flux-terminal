//! Bounded incremental Server-Sent Events decoder. No HTTP or I/O here.

const MAX_FRAME: usize = 64 * 1024;

#[derive(Default)]
pub(crate) struct Decoder {
    line: Vec<u8>,
    data: Vec<u8>,
    first_line: bool,
    after_cr: bool,
}

impl Decoder {
    pub(crate) fn new() -> Self {
        Self {
            first_line: true,
            ..Self::default()
        }
    }

    /// Advance the input slice until one event is ready or all bytes were
    /// consumed. The caller can process events one at a time without a batch queue.
    pub(crate) fn next(&mut self, input: &mut &[u8]) -> Result<Option<Vec<u8>>, crate::Error> {
        while let Some((&byte, rest)) = input.split_first() {
            *input = rest;
            if std::mem::take(&mut self.after_cr) && byte == b'\n' {
                continue;
            }
            if !matches!(byte, b'\r' | b'\n') {
                if self.line.len() == MAX_FRAME {
                    return Err(crate::Error::Limit);
                }
                self.line.push(byte);
                continue;
            }
            self.after_cr = byte == b'\r';
            let line = if std::mem::take(&mut self.first_line) {
                self.line
                    .strip_prefix(b"\xef\xbb\xbf")
                    .unwrap_or(&self.line)
            } else {
                &self.line
            };
            if line.is_empty() && !self.data.is_empty() {
                self.line.clear();
                // Last newline was inserted to join two data lines.
                self.data.pop();
                return Ok(Some(std::mem::take(&mut self.data)));
            }
            let field = if line == b"data" {
                Some(&[][..])
            } else {
                line.strip_prefix(b"data:")
            };
            if let Some(value) = field {
                let value = value.strip_prefix(b" ").unwrap_or(value);
                if self.data.len() + value.len() >= MAX_FRAME {
                    return Err(crate::Error::Limit);
                }
                self.data.extend_from_slice(value);
                self.data.push(b'\n');
            }
            self.line.clear();
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_fragmented_crlf_bom_comments_and_multiline() {
        let input = b"\xef\xbb\xbf: ready\r\nevent: chat\rdata: {\r\ndata: }\n\rdata:[DONE]\r\r";
        let mut decoder = Decoder::new();
        let mut events = Vec::new();
        for byte in input {
            let mut chunk = std::slice::from_ref(byte);
            if let Some(data) = decoder.next(&mut chunk).unwrap() {
                events.push(data);
            }
        }
        assert_eq!(events, vec![b"{\n}".to_vec(), b"[DONE]".to_vec()]);
    }

    #[test]
    fn rejects_oversized_lines_and_events() {
        let bytes = vec![b'x'; MAX_FRAME + 1];
        assert!(matches!(
            Decoder::new().next(&mut bytes.as_slice()),
            Err(crate::Error::Limit)
        ));
        let lines = format!("data: {}\ndata: xxxxxxx\n\n", "x".repeat(MAX_FRAME - 8));
        assert!(matches!(
            Decoder::new().next(&mut lines.as_bytes()),
            Err(crate::Error::Limit)
        ));
    }
}
