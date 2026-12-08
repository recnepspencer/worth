//! Lower opaque Store cursor reads and carry only measured, committed Query pages.
use worth_query_execution::facade::primary_graph::{
    KnownProjectedHeapBytes, WorthQueryApplicationRootWindow, WorthQueryApplicationRootWindowPage,
};
use worth_runtime_world::facade::HistoricalReadDenial;
use worth_store_application::{
    AdmittedQueryWindowBinding, AdmittedQueryWindowPage, HistoricalWindowRequest,
};

pub fn lower_window_request(request: HistoricalWindowRequest) -> WorthQueryApplicationRootWindow {
    let (resume, width, maximum_projected_bytes) = request.into_historical_window_parts();
    let window = match resume {
        Some((root, nonce)) => {
            WorthQueryApplicationRootWindow::after_root_entity_bound(root, nonce, width)
        }
        None => WorthQueryApplicationRootWindow::first(width),
    };
    window.with_max_projected_bytes(maximum_projected_bytes)
}

pub fn admit_executed_historical_page<Row: KnownProjectedHeapBytes>(
    page: WorthQueryApplicationRootWindowPage<Row>,
) -> Result<AdmittedQueryWindowPage<Row>, HistoricalReadDenial> {
    let (rows, progress, measured_bytes) = page.into_parts();
    if rows.len() != progress.returned_rows() || rows.len() != measured_bytes.len() {
        return Err(HistoricalReadDenial::CorruptStorage {
            subject: worth_relational::facade::storage::RelationalStorageSubject::Region(
                worth_relational::facade::identity::PartitionId(0),
            ),
        });
    }
    Ok(AdmittedQueryWindowPage::carry_executed_historical_window(
        rows,
        measured_bytes,
        Row::known_heap_bytes,
        progress.returned_rows(),
        AdmittedQueryWindowBinding {
            contract_digest: *progress.contract_digest(),
            request_binding_digest: *progress.request_binding_digest(),
            snapshot_version: progress.snapshot_version(),
        },
        progress.started_at_beginning(),
        progress.resume_anchor_proof(),
        progress.last_root_entity(),
        progress.has_more(),
    ))
}
