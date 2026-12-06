use worth_store_physical_format::wal_frame::WalFrameV1Assembly;

use crate::{
    artifact_store::{WalArtifactStoreDenial, WalFrameAppendPlan},
    LogSequenceNumber, WalLsnRange, WalSegmentGeneration, WalSegmentId,
};

/// Exact already-observed WAL tail supplied to the effect-free frame planner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalAppendFrontier {
    segment: WalSegmentId,
    generation: WalSegmentGeneration,
    valid_prefix_bytes: u64,
    last_lsn_end: Option<LogSequenceNumber>,
}

/// Immutable frame bytes paired with the frontier they establish if appended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedWalFrameAppend {
    frame: WalFrameAppendPlan,
    resulting_frontier: WalAppendFrontier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalFramePlanningDenial {
    RangeNotContiguous,
    InvalidFrame,
    LengthOverflow,
}

impl WalAppendFrontier {
    pub const fn empty(segment: WalSegmentId, generation: WalSegmentGeneration) -> Self {
        Self {
            segment,
            generation,
            valid_prefix_bytes: 0,
            last_lsn_end: None,
        }
    }

    pub const fn observed(
        segment: WalSegmentId,
        generation: WalSegmentGeneration,
        valid_prefix_bytes: u64,
        last_lsn_end: LogSequenceNumber,
    ) -> Self {
        Self {
            segment,
            generation,
            valid_prefix_bytes,
            last_lsn_end: Some(last_lsn_end),
        }
    }

    pub const fn segment(self) -> WalSegmentId {
        self.segment
    }

    pub const fn generation(self) -> WalSegmentGeneration {
        self.generation
    }

    pub const fn valid_prefix_bytes(self) -> u64 {
        self.valid_prefix_bytes
    }

    pub const fn last_lsn_end(self) -> Option<LogSequenceNumber> {
        self.last_lsn_end
    }
}

impl PlannedWalFrameAppend {
    pub const fn frame(&self) -> &WalFrameAppendPlan {
        &self.frame
    }

    pub const fn resulting_frontier(&self) -> WalAppendFrontier {
        self.resulting_frontier
    }

    pub fn into_parts(self) -> (WalFrameAppendPlan, WalAppendFrontier) {
        (self.frame, self.resulting_frontier)
    }
}

/// Plans immutable WAL bytes without reading a path or executing an effect.
pub fn plan_wal_frame_append(
    frontier: WalAppendFrontier,
    range: WalLsnRange,
    declared_identity: &str,
    payload: &[u8],
) -> Result<PlannedWalFrameAppend, WalFramePlanningDenial> {
    require_contiguous(frontier, range)?;
    let frame = crate::artifact_store::encode_wal_frame_at_frontier(
        frontier.segment.get(),
        frontier.generation.get(),
        range.start().get(),
        range.end_exclusive().get(),
        declared_identity,
        payload,
        frontier.valid_prefix_bytes,
        frontier.last_lsn_end.map(LogSequenceNumber::get),
    )
    .map_err(map_frame_denial)?;
    planned_at(frontier, range, frame)
}

/// Plans the frame whose payload the writer assembled in place, with the
/// same bytes, denials and resulting frontier as [`plan_wal_frame_append`]
/// over that payload. The payload is hashed where it lies and the sealed
/// frame is copied once into the plan's shared allocation.
pub fn plan_assembled_wal_frame_append(
    frontier: WalAppendFrontier,
    range: WalLsnRange,
    declared_identity: &str,
    assembly: WalFrameV1Assembly<'_>,
) -> Result<PlannedWalFrameAppend, WalFramePlanningDenial> {
    require_contiguous(frontier, range)?;
    let frame = crate::artifact_store::seal_wal_frame_at_frontier(
        [
            frontier.segment.get(),
            frontier.generation.get(),
            range.start().get(),
            range.end_exclusive().get(),
        ],
        declared_identity,
        assembly,
        frontier.valid_prefix_bytes,
        frontier.last_lsn_end.map(LogSequenceNumber::get),
    )
    .map_err(map_frame_denial)?;
    planned_at(frontier, range, frame)
}

fn require_contiguous(
    frontier: WalAppendFrontier,
    range: WalLsnRange,
) -> Result<(), WalFramePlanningDenial> {
    if frontier
        .last_lsn_end
        .is_some_and(|last| last != range.start())
    {
        return Err(WalFramePlanningDenial::RangeNotContiguous);
    }
    Ok(())
}

fn planned_at(
    frontier: WalAppendFrontier,
    range: WalLsnRange,
    frame: WalFrameAppendPlan,
) -> Result<PlannedWalFrameAppend, WalFramePlanningDenial> {
    let encoded_bytes = u64::try_from(frame.encoded_frame().len())
        .map_err(|_| WalFramePlanningDenial::LengthOverflow)?;
    let next_bytes = frontier
        .valid_prefix_bytes
        .checked_add(encoded_bytes)
        .ok_or(WalFramePlanningDenial::LengthOverflow)?;
    Ok(PlannedWalFrameAppend {
        frame,
        resulting_frontier: WalAppendFrontier::observed(
            frontier.segment,
            frontier.generation,
            next_bytes,
            range.end_exclusive(),
        ),
    })
}

fn map_frame_denial(denial: WalArtifactStoreDenial) -> WalFramePlanningDenial {
    match denial {
        WalArtifactStoreDenial::NonContiguousLsn => WalFramePlanningDenial::RangeNotContiguous,
        _ => WalFramePlanningDenial::InvalidFrame,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planning_is_path_free_and_advances_only_the_returned_frontier() {
        let segment = WalSegmentId::new(7).unwrap();
        let generation = WalSegmentGeneration::new(3).unwrap();
        let initial = WalAppendFrontier::empty(segment, generation);
        let first_range =
            WalLsnRange::new(LogSequenceNumber::new(11), LogSequenceNumber::new(13)).unwrap();
        let first = plan_wal_frame_append(initial, first_range, "member-a", b"redo-a").unwrap();
        assert_eq!(initial.valid_prefix_bytes(), 0);
        assert_eq!(
            first.resulting_frontier().last_lsn_end(),
            Some(LogSequenceNumber::new(13))
        );
        assert_eq!(first.frame().prefix_bytes_scanned(), 0);

        let second_range =
            WalLsnRange::new(LogSequenceNumber::new(13), LogSequenceNumber::new(14)).unwrap();
        let second = plan_wal_frame_append(
            first.resulting_frontier(),
            second_range,
            "member-b",
            b"redo-b",
        )
        .unwrap();
        assert_eq!(
            second.frame().valid_prefix_bytes(),
            first.resulting_frontier().valid_prefix_bytes()
        );
        assert_eq!(second.frame().prefix_bytes_scanned(), 0);
    }

    fn assembled(
        frontier: WalAppendFrontier,
        range: WalLsnRange,
        payload: &[u8],
    ) -> Result<PlannedWalFrameAppend, WalFramePlanningDenial> {
        let mut buffer = Vec::new();
        let mut assembly = WalFrameV1Assembly::begin(&mut buffer);
        assembly.payload_writer().extend_from_slice(payload);
        plan_assembled_wal_frame_append(frontier, range, "member-a", assembly)
    }

    #[test]
    fn an_assembled_frame_plans_the_same_bytes_digest_and_frontier() {
        let segment = WalSegmentId::new(4).unwrap();
        let generation = WalSegmentGeneration::new(2).unwrap();
        let range = |start, end| {
            WalLsnRange::new(LogSequenceNumber::new(start), LogSequenceNumber::new(end)).unwrap()
        };
        for (frontier, range, length) in [
            (
                WalAppendFrontier::empty(segment, generation),
                range(1, 2),
                1,
            ),
            (
                WalAppendFrontier::observed(segment, generation, 9_000, LogSequenceNumber::new(7)),
                range(7, 9),
                13_640,
            ),
        ] {
            let payload = vec![0x5a; length];
            let copied = plan_wal_frame_append(frontier, range, "member-a", &payload).unwrap();
            let shared = assembled(frontier, range, &payload).unwrap();
            assert_eq!(
                shared.frame().encoded_frame(),
                copied.frame().encoded_frame()
            );
            assert_eq!(shared.frame().frame_digest(), copied.frame().frame_digest());
            assert_eq!(
                shared.frame().admitted_header(),
                copied.frame().admitted_header()
            );
            assert_eq!(shared.resulting_frontier(), copied.resulting_frontier());
            assert_eq!(
                shared.frame().relative_path(),
                copied.frame().relative_path()
            );
            assert_eq!(
                shared.frame().sealed_frame().clone().bytes().as_ptr(),
                shared.frame().encoded_frame().as_ptr()
            );
            assert_eq!(
                shared.frame().sealed_frame().frame_digest(),
                shared.frame().frame_digest()
            );
        }
    }

    #[test]
    fn an_assembled_frame_is_refused_where_the_copying_plan_is_refused() {
        let segment = WalSegmentId::new(1).unwrap();
        let generation = WalSegmentGeneration::new(1).unwrap();
        let observed =
            WalAppendFrontier::observed(segment, generation, 88, LogSequenceNumber::new(9));
        let gap = WalLsnRange::new(LogSequenceNumber::new(10), LogSequenceNumber::new(11)).unwrap();
        assert_eq!(
            assembled(observed, gap, b"redo").err(),
            Some(WalFramePlanningDenial::RangeNotContiguous)
        );
        let next = WalLsnRange::new(LogSequenceNumber::new(9), LogSequenceNumber::new(10)).unwrap();
        assert_eq!(
            assembled(observed, next, b"").err(),
            Some(WalFramePlanningDenial::InvalidFrame)
        );
        assert_eq!(
            plan_wal_frame_append(observed, next, "member-a", b"").err(),
            Some(WalFramePlanningDenial::InvalidFrame)
        );
    }

    #[test]
    fn a_gap_cannot_be_planned_from_an_observed_frontier() {
        let frontier = WalAppendFrontier::observed(
            WalSegmentId::new(1).unwrap(),
            WalSegmentGeneration::new(1).unwrap(),
            88,
            LogSequenceNumber::new(9),
        );
        let range =
            WalLsnRange::new(LogSequenceNumber::new(10), LogSequenceNumber::new(11)).unwrap();
        assert_eq!(
            plan_wal_frame_append(frontier, range, "member", b"redo"),
            Err(WalFramePlanningDenial::RangeNotContiguous)
        );
    }
}
