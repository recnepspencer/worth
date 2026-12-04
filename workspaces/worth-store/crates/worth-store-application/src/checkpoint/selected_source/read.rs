//! Verified EOF transfers the ORIGINAL reader before another fallible consumer.
use super::*;
use worth_execution::{ExecutionImmutableBytes, ExecutionRequestArrayBuilder};

pub(super) fn selected(
    cut: &mut HomeReadCut,
    serving: &ServingPhysicalRuntime,
    request: &ExecutionRequest<'_, '_>,
) -> Result<Option<SelectedHomeManifest>, Denial> {
    request.consult().map_err(Denial::Execution)?;
    let records = serving.anchored_records().map_err(Denial::Unavailable)?;
    if cut.selected.is_none() {
        capture_selected_read(cut, &records, request)?;
        if cut.selected.is_none() {
            return Ok(None);
        }
    }
    let selected = cut
        .selected
        .as_mut()
        .expect("retained actual verified read");
    records
        .validate_read_membership(&selected.membership)
        .map_err(anchor_denial)?;
    if crate::checkpoint::manifest::is_derived_discarded(selected.bytes.as_ref()) {
        if !selected.membership.membership().members().is_empty() {
            return Err(Denial::Manifest(
                crate::checkpoint::HomeManifestDenial::Malformed,
            ));
        }
        return Ok(None);
    }
    if selected.expanded.is_none()
        && let Some((expanded, membership)) = crate::checkpoint::manifest_transport::expand(
            selected.bytes.as_ref(),
            &records,
            &selected.membership,
            request,
        )?
    {
        selected.membership = membership;
        selected.expanded = Some(expanded);
    }
    let bytes = selected.expanded.as_ref().unwrap_or(&selected.bytes);
    SelectedHomeManifest::from_verified_read(bytes.clone(), selected.membership.clone())
        .map(Some)
        .map_err(Denial::Manifest)
}

fn capture_selected_read(
    cut: &mut HomeReadCut,
    records: &AnchoredRecords<'_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), Denial> {
    let reader = cut.reader.as_ref().ok_or(Denial::ReadSourceBusy)?;
    let anchor =
        AnchoredRecordName::new(crate::registry::CHECKPOINT_ANCHOR).expect("closed Home anchor");
    let Some(mut stream) = records
        .open_payload_from(reader, request, anchor, 1 << 30)
        .map_err(anchor_denial)?
    else {
        // ONLY the actual SAME reader's anchor lookup establishes absence.
        return Ok(());
    };
    let bytes = read_selected_payload(&mut stream, request)?;
    retain_verified_read(cut, stream, bytes)
}

fn read_selected_payload(
    stream: &mut AnchoredRecordPayloadStream<'_, '_>,
    request: &ExecutionRequest<'_, '_>,
) -> Result<ExecutionImmutableBytes, Denial> {
    let size = usize::try_from(stream.payload_bytes()).map_err(|_| Denial::SizeLimit)?;
    let mut bytes =
        ExecutionRequestArrayBuilder::allocate(*request, size).map_err(Denial::Payload)?;
    let mut scratch = [0; 64 << 10];
    loop {
        let count = stream.read_next(&mut scratch).map_err(anchor_denial)?;
        if count == 0 {
            break;
        }
        bytes
            .extend_from_slice(&scratch[..count])
            .map_err(Denial::Payload)?;
    }
    Ok(bytes
        .seal()
        .map_err(Denial::Payload)?
        .into_immutable_bytes())
}

fn retain_verified_read(
    cut: &mut HomeReadCut,
    stream: AnchoredRecordPayloadStream<'_, '_>,
    bytes: ExecutionImmutableBytes,
) -> Result<(), Denial> {
    let reader = cut.reader.take().ok_or(Denial::ReadSourceBusy)?;
    let membership = match stream.into_verified_membership(reader) {
        Ok(membership) => membership,
        Err((_stream, reader)) => {
            cut.reader = Some(reader);
            return Err(Denial::ReadSourceBusy);
        }
    };
    cut.selected = Some(VerifiedHomeRead {
        membership,
        bytes,
        expanded: None,
    });
    Ok(())
}

pub(super) fn journal_payload(
    cut: &HomeReadCut,
    serving: &ServingPhysicalRuntime,
    name: OrderedJournalName,
    position: u64,
    limit: u64,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(OrderedJournalEntry, ExecutionImmutableBytes), Denial> {
    let journal = serving
        .ordered_journal(name)
        .map_err(Denial::JournalUnavailable)?;
    let mut stream = if let Some(selected) = &cut.selected {
        journal.open_payload_from_read(&selected.membership, request, position, limit)
    } else {
        journal.open_payload_from(
            cut.reader.as_ref().ok_or(Denial::ReadSourceBusy)?,
            request,
            position,
            limit,
        )
    }
    .map_err(journal_denial)?;
    let entry = stream.entry();
    let size = usize::try_from(entry.payload_bytes()).map_err(|_| Denial::SizeLimit)?;
    let mut bytes =
        ExecutionRequestArrayBuilder::allocate(*request, size).map_err(Denial::Payload)?;
    let mut scratch = [0; 64 << 10];
    loop {
        let count = stream.read_next(&mut scratch).map_err(journal_denial)?;
        if count == 0 {
            break;
        }
        bytes
            .extend_from_slice(&scratch[..count])
            .map_err(Denial::Payload)?;
    }
    let bytes = bytes
        .seal()
        .map_err(Denial::Payload)?
        .into_immutable_bytes();
    Ok((entry, bytes))
}
pub(super) fn anchor_denial(cause: AnchoredRecordReadFailure) -> Denial {
    match cause {
        AnchoredRecordReadFailure::Execution(cause) => Denial::Execution(cause),
        cause => Denial::Read(cause),
    }
}
pub(super) fn journal_denial(cause: OrderedJournalReadFailure) -> Denial {
    match cause {
        OrderedJournalReadFailure::Execution(cause) => Denial::Execution(cause),
        cause => Denial::JournalRead(cause),
    }
}
