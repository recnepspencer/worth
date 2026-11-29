//! Equality-index observations use positioned deltas when the image is staged.
use super::super::super::indexed_entity_selection::{
    applied, currentness_with_remaining, remains_equal,
};
use super::*;

pub(super) fn compare_indexed_selection(
    fact: &WorthQueryApplicationObservedFact,
    image: &FactReadImage<'_>,
    execution: &ExecutionRequest<'_, '_>,
    comparison: Comparison<'_>,
) -> Result<bool, Stop> {
    let FactReadImage {
        runtime,
        before,
        applied,
    } = *image;
    if let Comparison::Coupled(pair) = comparison {
        return applied::compare(
            fact,
            execution,
            runtime,
            before,
            Some(pair.after_own),
            pair.complete,
        )
        .map_err(Stop::Support);
    }
    if let Some(pin) = applied {
        return observed(
            applied::compare(fact, execution, runtime, before, None, pin).map_err(attempt_failure),
        );
    }
    let WorthQueryApplicationObservedFact::IndexedEntitySelection {
        candidate_limit,
        index_id,
        definition,
        entity_kind,
        locator,
        value,
        candidates,
    } = fact
    else {
        unreachable!("the fact dispatch selected the indexed entity coordinate");
    };
    observed(if matches!(comparison, Comparison::SourceCurrentness) {
        currentness_with_remaining(
            fact,
            runtime,
            execution,
            before,
            &mut candidate_limit.saturating_add(1),
        )
    } else {
        remains_equal(
            runtime,
            execution,
            before,
            *index_id,
            definition,
            *entity_kind,
            locator,
            value,
            *candidate_limit,
            candidates,
        )
        .map_err(attempt_failure)
    })
}
