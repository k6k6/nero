//! Bounded, exact text matching for reading positions whose grid pins were lost.
//! No history index, per-row hashes, or whole-buffer text snapshots are retained.

use crate::cursor::CursorPos;

pub(super) const CONTEXT_BYTES: usize = 128;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ContentAnchor {
    pub text: Vec<u8>,
    pub cursor: usize,
    failure: Vec<usize>,
}

impl ContentAnchor {
    /// A resize-aware fallback for applications which rewrap their output
    /// themselves with hard breaks and width-dependent indentation/padding.
    /// Whitespace positions are deliberately not eligible for this fallback.
    pub fn without_layout(&self) -> Option<Self> {
        let mut text = Vec::with_capacity(self.text.len());
        let mut cursor = None;
        let mut offset = 0;
        for line in self.text.split(|&b| b == b'\n') {
            let first = line.iter().position(|&b| b != b' ').unwrap_or(line.len());
            let last = line
                .iter()
                .rposition(|&b| b != b' ')
                .map_or(first, |i| i + 1);
            if (offset + first..offset + last).contains(&self.cursor) {
                cursor = Some(text.len() + self.cursor - offset - first);
            }
            text.extend_from_slice(&line[first..last]);
            offset += line.len() + 1;
        }
        Self::new(text, cursor?)
    }

    pub fn new(text: Vec<u8>, cursor: usize) -> Option<Self> {
        if text.is_empty() || cursor >= text.len() {
            return None;
        }
        let mut failure = vec![0; text.len()];
        let mut matched = 0;
        for i in 1..text.len() {
            while matched > 0 && text[i] != text[matched] {
                matched = failure[matched - 1];
            }
            if text[i] == text[matched] {
                matched += 1;
            }
            failure[i] = matched;
        }
        Some(Self {
            text,
            cursor,
            failure,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Found {
    pub first: Option<CursorPos>,
    pub second: Option<CursorPos>,
}

impl Found {
    pub fn unique(self) -> Option<CursorPos> {
        self.first.filter(|_| self.second.is_none())
    }
}

/// All targets share one text traversal and one bounded byte-to-position ring.
/// KMP bounds matching work even for long, repetitive terminal output.
pub(super) struct Matcher<'a> {
    anchors: &'a [ContentAnchor],
    matched: Vec<usize>,
    pub found: Vec<Found>,
    positions: Vec<CursorPos>,
    next: usize,
}

impl<'a> Matcher<'a> {
    pub fn new(anchors: &'a [ContentAnchor]) -> Self {
        Self {
            anchors,
            matched: vec![0; anchors.len()],
            found: vec![Found::default(); anchors.len()],
            positions: vec![
                CursorPos::default();
                anchors.iter().map(|a| a.text.len()).max().unwrap_or(1)
            ],
            next: 0,
        }
    }

    pub fn push(&mut self, byte: u8, position: CursorPos) {
        let size = self.positions.len();
        self.positions[self.next % size] = position;
        self.next += 1;
        for (i, anchor) in self.anchors.iter().enumerate() {
            if self.found[i].second.is_some() {
                continue;
            }
            let matched = &mut self.matched[i];
            while *matched > 0 && byte != anchor.text[*matched] {
                *matched = anchor.failure[*matched - 1];
            }
            if byte == anchor.text[*matched] {
                *matched += 1;
            }
            if *matched == anchor.text.len() {
                let index = self.next - anchor.text.len() + anchor.cursor;
                let cursor = self.positions[index % size];
                if self.found[i].first.is_none() {
                    self.found[i].first = Some(cursor);
                } else {
                    self.found[i].second = Some(cursor);
                }
                *matched = anchor.failure[*matched - 1];
            }
        }
    }

    pub fn ambiguous(&self) -> bool {
        self.found.iter().all(|found| found.second.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_overlap_and_maps_the_cursor_across_rows() {
        let anchors = vec![ContentAnchor::new(b"ababa".to_vec(), 2).unwrap()];
        let mut matcher = Matcher::new(&anchors);
        for (i, byte) in b"abababa".iter().enumerate() {
            matcher.push(
                *byte,
                CursorPos {
                    lnum: 1 + i as i32 / 3,
                    col: i as i32 % 3,
                    coladd: 0,
                },
            );
        }
        assert_eq!(matcher.found[0].first.unwrap().lnum, 1);
        assert_eq!(matcher.found[0].first.unwrap().col, 2);
        assert_eq!(matcher.found[0].second.unwrap().lnum, 2);
        assert_eq!(matcher.found[0].second.unwrap().col, 1);
        assert!(matcher.found[0].unique().is_none());
    }

    #[test]
    fn repetitive_prefixes_and_separate_targets_stay_exact() {
        let anchors = vec![
            ContentAnchor::new(b"aaaaab".to_vec(), 5).unwrap(),
            ContentAnchor::new(b"a\nc".to_vec(), 2).unwrap(),
        ];
        let mut matcher = Matcher::new(&anchors);
        for (i, byte) in b"aaaaaaaaab a\nc".iter().enumerate() {
            matcher.push(
                *byte,
                CursorPos {
                    lnum: 1,
                    col: i as i32,
                    coladd: 0,
                },
            );
        }
        assert_eq!(matcher.found[0].unique().unwrap().col, 9);
        assert_eq!(matcher.found[1].unique().unwrap().col, 13);
    }
    #[test]
    fn removes_application_layout_and_preserves_the_byte_position() {
        let anchor =
            ContentAnchor::new("\n  前缀-X-suffix \n next \n".as_bytes().to_vec(), 10).unwrap();
        let text = anchor.without_layout().unwrap();
        assert_eq!(text.text, "前缀-X-suffixnext".as_bytes());
        assert_eq!(text.cursor, 7);
        assert!(
            ContentAnchor::new(b"  text\n".to_vec(), 1)
                .unwrap()
                .without_layout()
                .is_none()
        );
        assert!(
            ContentAnchor::new(b"  text\n".to_vec(), 6)
                .unwrap()
                .without_layout()
                .is_none()
        );
    }
}
