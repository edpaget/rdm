//! Where each line of a text starts.

/// The lines of a text, by the byte each starts at.
pub(crate) struct Lines(Vec<usize>);

impl Lines {
    pub(crate) fn new(text: &str) -> Lines {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        Lines(starts)
    }

    /// The 1-based line the byte at `offset` is on.
    pub(crate) fn number(&self, offset: usize) -> u32 {
        let line = self.0.partition_point(|&start| start <= offset);
        u32::try_from(line).unwrap_or(u32::MAX)
    }

    /// The byte the line of the byte at `offset` starts at.
    pub(crate) fn start(&self, offset: usize) -> usize {
        self.0[self.0.partition_point(|&start| start <= offset) - 1]
    }

    /// The byte each line starts at, in order.
    pub(crate) fn starts(&self) -> &[usize] {
        &self.0
    }
}
