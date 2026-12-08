//! The Data tab: one entity page, the 1-hop ego-graph and a per-entity
//! disclosure probe, all read from one pinned snapshot that drops as soon as
//! the capture returns. A time-travel capture pins a recorded commit instead.
use std::num::NonZeroUsize;

use worth_query_host::facade::branches::CommitId;
use worth_query_host::facade::diagnostics::SchemaCatalog;
use worth_query_host::facade::inspect::{
    DynamicEntityPage, DynamicEntityRow, DynamicFieldValue, DynamicNeighborhood, InspectDenial,
    SnapshotInspect,
};
use worth_query_host::facade::primary_graph::DurableCompositeCommitIdentity;
use worth_query_host::{InstallableProgram, Session};

use crate::state::Selection;

const PAGE: NonZeroUsize = NonZeroUsize::new(25).unwrap();
const NEIGHBORS: NonZeroUsize = NonZeroUsize::new(32).unwrap();
const PROBE: NonZeroUsize = NonZeroUsize::MIN;
/// History entries a time-travel pin may visit to find its commit.
const HISTORY_WORK: NonZeroUsize = NonZeroUsize::new(4096).unwrap();

/// Whether the principal may see any record of one entity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntityProbe {
    pub entity: String,
    pub outcome: Result<(), InspectDenial>,
}

impl EntityProbe {
    pub fn disclosed(&self) -> bool {
        self.outcome.is_ok()
    }
}

#[derive(Clone, Debug, Default)]
pub struct DataView {
    pub entity: Option<String>,
    /// The commit read as of, when time-travelling.
    pub as_of: Option<CommitId>,
    /// The commit the pinned snapshot read, or why no snapshot was pinned.
    pub basis: Option<Result<CommitId, String>>,
    /// 1-based number of the shown page.
    pub page_number: usize,
    pub page: Option<Result<DynamicEntityPage, InspectDenial>>,
    pub neighborhood: Option<Result<DynamicNeighborhood, InspectDenial>>,
    pub probes: Vec<EntityProbe>,
}

pub(crate) fn capture<P: InstallableProgram>(
    session: &Session<'_, P>,
    schema: &SchemaCatalog,
    selection: &mut Selection,
) -> DataView {
    if selection.entity.is_none() {
        selection.entity = schema.entities.first().map(|e| e.name.clone());
    }
    let mut view = DataView {
        entity: selection.entity.clone(),
        as_of: selection.time_travel,
        page_number: selection.cursors.len() + 1,
        ..DataView::default()
    };
    match selection.time_travel {
        Some(commit) => match recorded(commit) {
            Some(durable) => match session.snapshot_at_recorded_commit(durable, HISTORY_WORK) {
                Ok(snapshot) => read(
                    &snapshot.inspect(),
                    *snapshot.selected_commit(),
                    schema,
                    selection,
                    &mut view,
                ),
                Err(denial) => view.basis = Some(Err(format!("{denial:?}"))),
            },
            None => {
                view.basis = Some(Err(
                    "A Memory Home's commits are not recorded durably".into()
                ))
            }
        },
        None => match session.pin_snapshot() {
            Ok(snapshot) => read(
                &snapshot.inspect(),
                *snapshot.selected_commit(),
                schema,
                selection,
                &mut view,
            ),
            Err(denial) => view.basis = Some(Err(format!("{denial:?}"))),
        },
    }
    view
}

/// The durable coordinate of a commit of a Directory Home.
fn recorded(commit: CommitId) -> Option<DurableCompositeCommitIdentity> {
    let owner = commit.owner_identity().durable()?;
    Some(DurableCompositeCommitIdentity::from_recorded(
        owner,
        commit.ordinal(),
    ))
}

fn read<P: InstallableProgram>(
    inspect: &SnapshotInspect<'_, '_, '_, P>,
    basis: CommitId,
    schema: &SchemaCatalog,
    selection: &mut Selection,
    view: &mut DataView,
) {
    view.basis = Some(Ok(basis));
    view.probes = schema
        .entities
        .iter()
        .map(|entity| EntityProbe {
            entity: entity.name.clone(),
            outcome: inspect.entities(&entity.name, None, PROBE).map(drop),
        })
        .collect();
    let Some(entity) = selection.entity.clone() else {
        return;
    };
    let page = inspect.entities(&entity, selection.cursors.last(), PAGE);
    if selection.focus.is_none() {
        selection.focus = first_row(&page).map(|key| (entity.clone(), key));
    }
    if let Some((focus_entity, key)) = &selection.focus {
        view.neighborhood = Some(inspect.neighborhood(focus_entity, key, NEIGHBORS));
    }
    view.page = Some(page);
}

fn first_row(page: &Result<DynamicEntityPage, InspectDenial>) -> Option<String> {
    page.as_ref().ok()?.rows.first().map(|row| row.key.clone())
}

/// Formats one dynamic field value for display and client-side filtering.
pub fn field_value_text(value: &DynamicFieldValue) -> String {
    match value {
        DynamicFieldValue::Null | DynamicFieldValue::Secret(None) => "null".into(),
        DynamicFieldValue::Secret(Some(_)) => "<redacted>".into(),
        DynamicFieldValue::Bool(b) => b.to_string(),
        DynamicFieldValue::I64(n) => n.to_string(),
        DynamicFieldValue::U64(n) => n.to_string(),
        DynamicFieldValue::F64Bits(bits) => f64::from_bits(*bits).to_string(),
        DynamicFieldValue::Text(text) => format!("{text:?}"),
        DynamicFieldValue::BytesLen(len) => format!("<{len} bytes>"),
        DynamicFieldValue::EntityRef(Some(key)) => format!("→ {key}"),
        DynamicFieldValue::EntityRef(None) => "→ ⊘".into(),
        DynamicFieldValue::Formatted(text) => text.clone(),
    }
}

/// Case-insensitive client-side row filter over key and all disclosed fields.
pub fn row_matches_filter(row: &DynamicEntityRow, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }
    if row.key.to_ascii_lowercase().contains(&needle) {
        return true;
    }
    row.fields
        .values()
        .any(|v| field_value_text(v).to_ascii_lowercase().contains(&needle))
}
