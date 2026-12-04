//! Borrowed, sorted frame coordinates and their complete command shape.

use worth_store_physical_format::{ExtentArenaRange, RecordArtifactFile};

use super::super::ExecutionBasisDenial;

#[derive(Clone, Copy)]
pub(super) struct Span<'a> {
    pub(super) artifact: RecordArtifactFile,
    pub(super) offset: u64,
    pub(super) bytes: &'a [u8],
}

pub(super) struct CommandShape {
    pub(super) count: usize,
    pub(super) payload_bytes: u64,
    pub(super) largest_payload: u64,
}

pub(super) fn visit_commands(
    spans: &[Span<'_>],
    source_artifacts: &[RecordArtifactFile],
    protected_ranges: &[ExtentArenaRange],
    destination_ranges: &[ExtentArenaRange],
    mut visit: impl FnMut(RecordArtifactFile, u64, u64, &[Span<'_>]) -> Result<(), ExecutionBasisDenial>,
) -> Result<(), ExecutionBasisDenial> {
    let mut destinations = destination_ranges.iter().copied().peekable();
    let mut protected = protected_ranges.iter().copied().peekable();
    let mut start = 0;
    while let Some(first) = spans.get(start) {
        let artifact = first.artifact;
        if let RecordArtifactFile::ExtentArena { arena } = artifact {
            let range = destinations.next().ok_or(ExecutionBasisDenial::Invalid)?;
            if range.arena().get() != arena
                || destinations
                    .peek()
                    .is_some_and(|next| range.overlaps(*next))
            {
                return Err(ExecutionBasisDenial::Invalid);
            }
            while protected.peek().is_some_and(|prior| {
                prior.arena() < range.arena()
                    || (prior.arena() == range.arena() && prior.end() <= range.offset())
            }) {
                protected.next();
            }
            if protected.peek().is_some_and(|prior| range.overlaps(*prior)) {
                return Err(ExecutionBasisDenial::Invalid);
            }
            let mut end = start;
            let mut prior_end = range.offset();
            while let Some(span) = spans
                .get(end)
                .filter(|span| span.artifact == artifact && span.offset < range.end())
            {
                prior_end = span_end(span, prior_end)?;
                if prior_end > range.end() {
                    return Err(ExecutionBasisDenial::Invalid);
                }
                end += 1;
            }
            if end == start {
                return Err(ExecutionBasisDenial::Invalid);
            }
            visit(artifact, range.offset(), range.length(), &spans[start..end])?;
            start = end;
        } else {
            if source_artifacts.binary_search(&artifact).is_ok() {
                return Err(ExecutionBasisDenial::Invalid);
            }
            let mut end = start;
            let mut length = 0;
            while let Some(span) = spans.get(end).filter(|span| span.artifact == artifact) {
                if span.offset != length {
                    return Err(ExecutionBasisDenial::Invalid);
                }
                length = span_end(span, length)?;
                end += 1;
            }
            visit(artifact, 0, length, &spans[start..end])?;
            start = end;
        }
    }
    if destinations.next().is_some() {
        return Err(ExecutionBasisDenial::Invalid);
    }
    Ok(())
}

fn span_end(span: &Span<'_>, prior_end: u64) -> Result<u64, ExecutionBasisDenial> {
    if span.offset < prior_end || span.bytes.is_empty() {
        return Err(ExecutionBasisDenial::Invalid);
    }
    span.offset
        .checked_add(span.bytes.len() as u64)
        .ok_or(ExecutionBasisDenial::Invalid)
}

pub(super) fn analyze(
    spans: &[Span<'_>],
    source_artifacts: &[RecordArtifactFile],
    protected_ranges: &[ExtentArenaRange],
    destination_ranges: &[ExtentArenaRange],
) -> Result<CommandShape, ExecutionBasisDenial> {
    let mut shape = CommandShape {
        count: 0,
        payload_bytes: 0,
        largest_payload: 0,
    };
    visit_commands(
        spans,
        source_artifacts,
        protected_ranges,
        destination_ranges,
        |_, _, length, _| shape.add(length),
    )?;
    Ok(shape)
}

impl CommandShape {
    fn add(&mut self, bytes: u64) -> Result<(), ExecutionBasisDenial> {
        self.count = self
            .count
            .checked_add(1)
            .ok_or(ExecutionBasisDenial::Invalid)?;
        self.payload_bytes = self
            .payload_bytes
            .checked_add(bytes)
            .ok_or(ExecutionBasisDenial::Invalid)?;
        self.largest_payload = self.largest_payload.max(bytes);
        Ok(())
    }
}
