//! Inline pages built unsealed for a WAL binding that seals them once, at
//! the page LSN it assigns.
use super::durable_page::{fill_inline_records, inspect_inline_page, new_inline_page};
use super::{AppendedInlineRecord, InlinePageDenial, InlineRecordAppend};
use crate::record_framing::{durable_frame_page_lsn, write_unsealed_durable_header};
use crate::{
    DurableFrameKind, PageGenerationCell, PersistedPhysicalDataFrameSubject, PhysicalGeneration,
    PhysicalGenerationAuthority, PhysicalRecordFormatDeclaration, UnsealedDataFrame,
};

/// An empty genesis inline page for `page`, unsealed.
pub fn encode_unsealed_inline_page(
    format: PhysicalRecordFormatDeclaration,
    page: PageGenerationCell,
) -> UnsealedDataFrame {
    UnsealedDataFrame::from_encoder(
        PersistedPhysicalDataFrameSubject::InlinePage(page),
        format,
        crate::PhysicalPageLsn::GENESIS,
        new_inline_page(format, page),
    )
}

/// `append_inline_records_owned`, leaving the page unsealed at the page LSN
/// `existing` carried (genesis for a new page).
pub fn append_unsealed_inline_records(
    format: PhysicalRecordFormatDeclaration,
    candidate_page: PageGenerationCell,
    existing: Option<Vec<u8>>,
    records: &[InlineRecordAppend<'_>],
) -> Result<(UnsealedDataFrame, Vec<AppendedInlineRecord>), InlinePageDenial> {
    let (page, appended) = fill_inline_records(format, candidate_page, existing, records)?;
    let page_lsn = durable_frame_page_lsn(&page);
    Ok((
        UnsealedDataFrame::from_encoder(
            PersistedPhysicalDataFrameSubject::InlinePage(candidate_page),
            format,
            page_lsn,
            page,
        ),
        appended,
    ))
}

/// Copies an admitted inline page to the successor page `generation`,
/// unsealed. Record slots and payload bytes stay in place, and the previous
/// page LSN stays until the seal writes the rewrite's page LSN.
pub fn rebase_inline_page_generation(
    format: PhysicalRecordFormatDeclaration,
    page: &[u8],
    generation: u64,
) -> Result<UnsealedDataFrame, InlinePageDenial> {
    if page.len() != format.page_bytes() as usize {
        return Err(InlinePageDenial::InvalidGeometry);
    }
    let current = inspect_inline_page(format, page)?;
    if generation <= current.page_cell().generation().get() {
        return Err(InlinePageDenial::InvalidPageIdentity);
    }
    let successor = PhysicalGeneration::from_raw(generation)
        .map_err(|_| InlinePageDenial::InvalidPageIdentity)?;
    let cell = PhysicalGenerationAuthority::for_canonical_physical_format()
        .page_cell(current.segment(), current.page())
        .with_page_generation(successor);
    let mut bytes = page.to_vec();
    write_unsealed_durable_header(&mut bytes, DurableFrameKind::InlinePage, format, generation);
    Ok(UnsealedDataFrame::from_encoder(
        PersistedPhysicalDataFrameSubject::InlinePage(cell),
        format,
        current.page_lsn(),
        bytes,
    ))
}
