//! Fold the Store-owned prefix and externalize only live pre-extent outputs.
use std::collections::{BTreeMap, BTreeSet};
use worth_execution::ExecutionRequest;
use worth_query_execution_obligations::facade::query_obligations::{
    QueryColdObligationFold, QueryEndedIncarnation, QueryObligationDenial as Denial,
    QueryObligationFrame, QueryObligationLedger, QueryObligationsMedium, QueryOutputBlob,
};

pub(super) fn read(
    medium: &dyn QueryObligationsMedium,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(QueryObligationLedger, QueryEndedIncarnation), Denial> {
    let mut fold = QueryColdObligationFold::new(medium.home());
    let mut legacy_positions = BTreeMap::new();
    while let Some(bytes) = medium.read_frame(
        request,
        fold.ledger()
            .position()
            .checked_add(1)
            .ok_or(Denial::IdentityExhausted)?,
    )? {
        request.consult().map_err(Denial::Execution)?;
        let (frame, legacy) = QueryObligationFrame::readmit_with_legacy_outputs(&bytes)?;
        for (blob, _) in legacy {
            legacy_positions.entry(blob).or_insert(frame.position());
        }
        fold.readmit(frame)?;
    }
    if !legacy_positions.is_empty() {
        externalize_live_legacy_outputs(medium, request, fold.ledger(), &legacy_positions)?;
    }
    // The old process has ended. Its admitted original rows remain witnesses
    // until cold release is published.
    Ok(fold.finish())
}

fn externalize_live_legacy_outputs(
    medium: &dyn QueryObligationsMedium,
    request: &ExecutionRequest<'_, '_>,
    ledger: &QueryObligationLedger,
    legacy_positions: &BTreeMap<QueryOutputBlob, u64>,
) -> Result<(), Denial> {
    let references = ledger.output_blob_references();
    let mut by_frame = BTreeMap::<u64, BTreeSet<QueryOutputBlob>>::new();
    for blob in references.retained() {
        if let Some(&position) = legacy_positions.get(blob) {
            by_frame.entry(position).or_default().insert(*blob);
        }
    }
    for (position, required) in by_frame {
        let bytes = medium
            .read_frame(request, position)?
            .ok_or(Denial::PrefixMismatch)?;
        let (_, legacy) = QueryObligationFrame::readmit_with_legacy_outputs(&bytes)?;
        let mut payloads = BTreeMap::new();
        for (blob, payload) in legacy {
            if required.contains(&blob) {
                payloads.entry(blob).or_insert(payload);
            }
        }
        if payloads.len() != required.len() {
            return Err(Denial::PrefixMismatch);
        }
        let retained = medium.retain_output_blobs(
            request,
            payloads.values().map(|bytes| bytes.to_vec()).collect(),
        )?;
        if !retained.into_iter().eq(payloads.into_keys()) {
            return Err(Denial::Checksum);
        }
    }
    Ok(())
}
