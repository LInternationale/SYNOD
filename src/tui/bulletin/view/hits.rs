//! Project search hits onto complete graphemes, then choose a window in columns.
use super::{Terms, clipped, width};
use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

pub(super) struct Field<'a> {
    text: &'a str,
    marked: Vec<bool>,
}

struct Glyph<'a> {
    text: &'a str,
    column: usize,
    end: usize,
    hit: bool,
}

impl<'a> Field<'a> {
    pub(super) fn new(text: &'a str, terms: &Terms) -> Self {
        let mut marked = Vec::new();
        if !terms.words().is_empty() {
            let folded = text.to_lowercase();
            for word in terms.words() {
                for (offset, part) in folded.match_indices(word) {
                    marked.resize(folded.len(), false);
                    marked[offset..offset + part.len()].fill(true);
                }
            }
        }
        Self { text, marked }
    }

    pub(super) fn matched(&self) -> bool {
        !self.marked.is_empty()
    }

    fn glyphs<'s>(&'s self, span: &'s Span<'_>) -> impl Iterator<Item = Glyph<'s>> {
        let (mut folded, mut column) = (0, 0);
        span.styled_graphemes(Style::default()).map(move |glyph| {
            let lower_len: usize = glyph
                .symbol
                .chars()
                .flat_map(char::to_lowercase)
                .map(char::len_utf8)
                .sum();
            let end = column + width(glyph.symbol);
            let hit = self
                .marked
                .get(folded..folded + lower_len)
                .is_some_and(|mask| mask.contains(&true));
            let part = Glyph {
                text: glyph.symbol,
                column,
                end,
                hit,
            };
            folded += lower_len;
            column = end;
            part
        })
    }

    fn skip(&self, span: &Span<'_>, total: usize, limit: usize) -> usize {
        if total <= limit {
            return 0;
        }
        let mut hit = self
            .glyphs(span)
            .skip_while(|g| !g.hit)
            .take_while(|g| g.hit);
        let Some(first) = hit.next() else {
            return 0;
        };
        let right = hit.last().map_or(first.end, |g| g.end);
        if right < limit {
            return 0;
        }
        let context = limit.saturating_sub(right - first.column + 2) / 2;
        first.column.saturating_sub(context).min(total + 1 - limit)
    }

    pub(super) fn line(self, limit: usize, style: Style) -> Line<'a> {
        if limit < 4 || !self.matched() {
            return Line::styled(clipped(self.text, limit), style);
        }
        let span = Span::raw(self.text);
        let total = span.width();
        let skip = self.skip(&span, total, limit);
        let mut visible = self
            .glyphs(&span)
            .skip_while(|g| g.column < skip)
            .peekable();
        let start = visible.peek().map_or(0, |g| g.column);
        let mut spans = Vec::new();
        if start > 0 {
            spans.push(Span::styled("…", style));
        }
        let end = start + limit - usize::from(start > 0);
        let clipped_right = total > end;
        let highlight = style
            .remove_modifier(Modifier::DIM)
            .add_modifier(Modifier::UNDERLINED);
        for g in visible.take_while(|g| g.end <= end - usize::from(clipped_right)) {
            let paint = if g.hit { highlight } else { style };
            if let Some(last) = spans.last_mut().filter(|s| s.style == paint) {
                last.content.to_mut().push_str(g.text);
            } else {
                spans.push(Span::styled(g.text.to_owned(), paint));
            }
        }
        if clipped_right {
            spans.push(Span::styled("…", style));
        }
        Line::from(spans)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(text: &str, query: &str, limit: usize) -> (String, String) {
        let style = Style::default().add_modifier(Modifier::DIM);
        let line = Field::new(text, &Terms::new(query)).line(limit, style);
        assert!(line.width() <= limit);
        let mut shown = String::new();
        let mut hits = String::new();
        for span in line.spans {
            shown.push_str(&span.content);
            if span.style.add_modifier.contains(Modifier::UNDERLINED) {
                assert!(!span.style.add_modifier.contains(Modifier::DIM));
                hits.push_str(&span.content);
            }
        }
        (shown, hits)
    }

    #[test]
    fn highlights_overlap_once_and_wrap_whole_original_graphemes() {
        let title = "İstanbul Café e\u{301} 👩‍💻";
        let (shown, hits) = field(title, "i É e 💻", 40);
        assert_eq!(shown, title);
        assert_eq!(hits, "İée\u{301}👩‍💻");
        let (shown, hits) = field("Diagram", "Dia IAG gram", 7);
        assert_eq!(shown, "Diagram");
        assert_eq!(hits, "Diagram");
        assert_eq!(field("标题", "图", 4).1, "");
        assert_eq!(field("Title", "", 2).0, "T…");
    }

    #[test]
    fn hit_near_the_end_or_middle_survives_width_changes() {
        let title = "标题中的前文与更多内容 · 折线图";
        for limit in 0..=width(title) {
            let (shown, hits) = field(title, "图", limit);
            if limit >= 4 {
                assert!(shown.ends_with('图'));
                assert_eq!(hits, "图");
            }
        }
        let (shown, hits) = field("very long prefix — 校验 — plenty after", "校验", 16);
        assert!(shown.starts_with('…'));
        assert!(shown.ends_with('…'));
        assert_eq!(hits, "校验");
        assert_eq!(field("first, then the rest", "FIRST", 8).0, "first, …");
        assert_eq!(field("xxxxxxxABCDEFGH", "abcdefgh", 5).1, "ABC");
    }
}
