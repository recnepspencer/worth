//! Passive observation of wave scheduling decisions on one thread (#254).
//! Recording never changes control flow; it runs only under an installed
//! `WorthQueryExecutionObservation` and clears with it.

/// Adds work the wave charged, only while observed. Qualified use charges
/// its marking, comparisons and lookups here too: it is scheduling work.
pub(in crate::domain_computation::primary_graph) fn charged(units: u64) {
    worth_query_execution_lineage::facade::domain_computation::execution_observation::record_wave_charged(units);
}
/// Counts retained candidate reads qualified use visited in one lookup,
/// only while observed: an index visits the entries it needs, a scan all.
pub(in crate::domain_computation::primary_graph) fn visited_retained_reads(entries: u64) {
    worth_query_execution_lineage::facade::domain_computation::execution_observation::record_retained_reads_visited(entries);
}

/// Counts completed rows a quiescent outgoing reclosure ran again (PR C §4).
pub(super) fn record_outgoing_rows_revisited(rows: u64) {
    worth_query_execution_lineage::facade::domain_computation::execution_observation::record_outgoing_rows_revisited(rows);
}

/// Records one event, formatted only while observed.
pub(super) fn record(event: impl FnOnce() -> String) {
    worth_query_execution_lineage::facade::domain_computation::execution_observation::record_wave_event(event);
}

/// Records one task prepare outcome, formatted only while observed.
pub(super) fn record_prepare<S: super::ApplicationSchema>(
    i: usize,
    task: &super::Scheduled<S>,
    prepared: &Result<super::PlannedOutput, super::SynchronousOutputFailure>,
) {
    record(|| {
        let outcome = match prepared {
            Ok(super::PlannedOutput::Prepared(parent)) => {
                if parent.is_some() {
                    "prepared"
                } else {
                    "prepared-none"
                }
            }
            Ok(super::PlannedOutput::Recapture) => "recapture",
            Err(_) => "refused",
        };
        // The record's own coordinates: its derived `Debug` would print the
        // compiler's unstable type name for the kind marker.
        let source = task.key.as_ref().map_or("None".into(), |key| {
            let id = key.scope;
            format!(
                "Some(RecordId {{ partition_id: {:?}, local_slot: {:?}, generation: {:?} }})",
                id.partition_id, id.local_slot, id.generation
            )
        });
        format!(
            "prepare task={i} subject={} family={} source={source} {outcome}",
            task.subject,
            task.tree.family(),
        )
    });
}
