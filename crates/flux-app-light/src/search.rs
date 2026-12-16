//! Local, literal search over a bounded snapshot of terminal rows.

use crate::{
    painter::{Painter, text_width},
    panes::PixelRect,
};

pub const MAX_QUERY_CHARS: usize = 128;
pub const MAX_MATCHES: usize = 1024;
pub const SEARCH_SCROLLBACK_LIMIT: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub line_index: usize,
    /// Character offset and length in the original row, not UTF-8 bytes.
    pub col: usize,
    pub len: usize,
}

#[derive(Default)]
pub struct SearchState {
    open: bool,
    query: String,
    matches: Vec<SearchMatch>,
    current: usize,
    total_lines: usize,
    visible_rows: usize,
}

impl SearchState {
    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    pub fn current_index(&self) -> Option<usize> {
        (!self.matches.is_empty()).then_some(self.current)
    }

    /// Reject controls and overlong edits atomically, counting Unicode scalars.
    pub fn push_str(&mut self, s: &str) -> bool {
        let room = MAX_QUERY_CHARS - self.query.chars().count();
        if s.is_empty()
            || s.chars().take(room + 1).count() > room
            || s.chars().any(char::is_control)
        {
            return false;
        }
        self.query.push_str(s);
        true
    }

    pub fn backspace(&mut self) -> bool {
        self.query.pop().is_some()
    }

    pub fn recompute(&mut self, lines: &[String], visible_rows: usize) {
        self.total_lines = lines.len();
        self.visible_rows = visible_rows;
        self.matches.clear();
        self.current = 0;
        if self.query.is_empty() {
            return;
        }
        let needle = self.query.to_lowercase();
        // Scan from the bottom so that a full result set keeps the newest
        // matches. Store them in reading order for cyclic navigation.
        'rows: for (line_index, line) in lines.iter().enumerate().rev() {
            let folded = line.to_lowercase();
            let mut hits = folded.rmatch_indices(needle.as_str()).peekable();
            if hits.peek().is_none() {
                continue;
            }
            // Lowercasing may expand a scalar (e.g. İ → i + combining dot).
            // Map the folded byte boundaries back to original character offsets.
            let mut byte = 0;
            let starts: Vec<_> = line
                .chars()
                .map(|ch| {
                    let start = byte;
                    byte += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
                    start
                })
                .collect();
            for (start, text) in hits {
                let col = starts.partition_point(|&byte| byte <= start) - 1;
                let end = starts.partition_point(|&byte| byte < start + text.len());
                self.matches.push(SearchMatch {
                    line_index,
                    col,
                    len: end - col,
                });
                if self.matches.len() == MAX_MATCHES {
                    break 'rows;
                }
            }
        }
        self.matches.reverse();
        self.current = self.matches.len().saturating_sub(1);
    }

    /// During navigation, refresh the snapshot without restarting at the
    /// newest match every time. If the hit disappeared, use the new default.
    pub fn refresh(&mut self, lines: &[String], visible_rows: usize) {
        let previous = self.matches.get(self.current).copied();
        self.recompute(lines, visible_rows);
        if let Some(previous) = previous
            && let Some(index) = self.matches.iter().position(|hit| *hit == previous)
        {
            self.current = index;
        }
    }

    pub fn next(&mut self) -> Option<&SearchMatch> {
        self.current = (self.current_index()? + 1) % self.matches.len();
        self.matches.get(self.current)
    }

    pub fn prev(&mut self) -> Option<&SearchMatch> {
        self.current = self
            .current_index()?
            .checked_sub(1)
            .unwrap_or(self.matches.len() - 1);
        self.matches.get(self.current)
    }

    pub fn scroll_lines_from_bottom(&self) -> usize {
        self.matches.get(self.current).map_or(0, |hit| {
            self.total_lines
                .saturating_sub(self.visible_rows)
                .saturating_sub(hit.line_index)
        })
    }
}

pub fn bar_rect(workspace: PixelRect, row_h: i32) -> Option<PixelRect> {
    let y0 = workspace.y1.checked_sub(row_h.checked_add(8)?)?;
    (row_h > 0 && workspace.x1 > workspace.x0 && y0 >= workspace.y0)
        .then_some(PixelRect { y0, ..workspace })
}

pub fn render(painter: &mut Painter<'_>, rect: PixelRect, search: &SearchState) {
    let theme = painter.theme;
    for (bottom, color) in [
        (rect.y1, theme.header_focused_bg),
        ((rect.y0 + 1).min(rect.y1), theme.accent),
    ] {
        painter.fill(PixelRect { y1: bottom, ..rect }, color);
    }
    let count = search.match_count();
    let counter = format!(
        "[{}/{count}]",
        search.current_index().map_or(0, |index| index + 1)
    );
    let counter_color = if count == 0 && !search.query().is_empty() {
        theme.red
    } else {
        theme.green
    };
    let help = "Enter/Shift+Enter · Esc";
    let cell_w = painter.metrics.cell_width;
    let left = rect.x0 + 4;
    let help_x = rect.x1 - 4 - text_width(help, cell_w);
    let show_help =
        help_x - text_width(&counter, cell_w) - text_width("Search: ", cell_w) >= left + 8;
    let counter_right = if show_help { help_x - 4 } else { rect.x1 - 4 };
    let counter_x = (counter_right - text_width(&counter, cell_w)).max(left);
    for (x, right, text, color) in [
        (
            left,
            counter_x - 4,
            format!("Search: {}", search.query()).as_str(),
            theme.bright,
        ),
        (counter_x, counter_right, counter.as_str(), counter_color),
        (
            help_x,
            rect.x1,
            if show_help { help } else { "" },
            theme.muted,
        ),
    ] {
        if x < right && !text.is_empty() {
            painter.label(PixelRect { x1: right, ..rect }, x, text, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer;
    use cosmic_text::{Buffer, FontSystem, Metrics, SwashCache};

    #[test]
    fn literal_unicode_matches_and_original_columns() {
        let mut search = SearchState::default();
        search.push_str("CAFÉ.");
        search.recompute(&["💡café. CAFE! Café.".into()], 1);
        assert_eq!(search.match_count(), 2);
        assert_eq!(search.current_index(), Some(1));
        assert_eq!(
            search.next(),
            Some(&SearchMatch {
                line_index: 0,
                col: 1,
                len: 5
            })
        );
        let mut search = SearchState::default();
        search.push_str("i\u{307}X");
        search.recompute(&["aİx".into()], 1);
        assert_eq!(
            search.next(),
            Some(&SearchMatch {
                line_index: 0,
                col: 1,
                len: 2
            })
        );
    }

    #[test]
    fn bounded_query_and_matches() {
        let mut search = SearchState::default();
        search.open();
        for control in ["\r", "\n", "\t", "x\x1b"] {
            assert!(!search.push_str(control));
        }
        assert!(search.push_str(&"é".repeat(MAX_QUERY_CHARS)));
        assert!(!search.push_str("a"));
        assert!(search.backspace());
        assert_eq!(search.query().chars().count(), MAX_QUERY_CHARS - 1);
        search.close();
        assert!(!search.is_open());
        assert!(search.query().is_empty());
        search.push_str("x");
        search.recompute(&vec!["X".into(); MAX_MATCHES + 4], 20);
        assert_eq!(search.match_count(), MAX_MATCHES);
        assert_eq!(search.next().unwrap().line_index, 4);
        assert_eq!(search.prev().unwrap().line_index, MAX_MATCHES + 3);
    }

    #[test]
    fn cyclic_navigation_and_scroll_offset() {
        let mut search = SearchState::default();
        let lines = ["hit".into(), "a".into(), "hit hit".into(), "z".into()];
        assert!(search.next().is_none());
        assert!(search.prev().is_none());
        assert_eq!(search.scroll_lines_from_bottom(), 0);
        search.push_str("hit");
        search.recompute(&lines, 2);
        assert_eq!(search.scroll_lines_from_bottom(), 0);
        assert_eq!(search.next().unwrap().line_index, 0);
        assert_eq!(search.scroll_lines_from_bottom(), 2);
        search.refresh(&lines, 2);
        assert_eq!(search.prev().unwrap().col, 4);
        assert_eq!(search.prev().unwrap().col, 0);
    }

    #[test]
    fn renders_with_clip() {
        let workspace = PixelRect {
            x0: 0,
            y0: 0,
            x1: 360,
            y1: 40,
        };
        let mut font_system = FontSystem::new();
        let metrics = renderer::measure_metrics(&mut font_system, 14.0);
        let row_h = metrics.cell_height.max(1.0) as i32;
        let mut buffer = Buffer::new(
            &mut font_system,
            Metrics::new(14.0, metrics.cell_height.max(1.0)),
        );
        let mut pixels = vec![0; 360 * 40];
        let rect = bar_rect(workspace, row_h).unwrap();
        assert_eq!(rect.y1 - rect.y0, row_h + 8);
        assert!(bar_rect(workspace, 40).is_none());
        let mut painter = Painter {
            theme: &crate::theme::Theme::default(),
            pixels: &mut pixels,
            width: 360,
            height: 40,
            metrics: &metrics,
            font_system: &mut font_system,
            swash_cache: &mut SwashCache::new(),
            buffer: &mut buffer,
        };
        let mut search = SearchState::default();
        search.open();
        search.push_str("café");
        render(&mut painter, rect, &search);
        assert_eq!(pixels[(rect.y0 as usize - 1) * 360], 0);
        assert_ne!(pixels[rect.y0 as usize * 360], 0);
        assert_ne!(
            pixels[(rect.y0 as usize + 1) * 360],
            pixels[rect.y0 as usize * 360]
        );
    }
}
