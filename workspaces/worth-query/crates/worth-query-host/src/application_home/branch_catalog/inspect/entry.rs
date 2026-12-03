//! `session.inspect()` and `snapshot.inspect()`: pages of an entity's shown
//! records and a shown record's one-hop neighborhood.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use worth_query_execution::facade::application_home_integration::WorthQueryInspectedField;

use super::engine::{inspecting, observation, schema_digest, Inspector};
use super::render::{field_value, open_cursor, seal_cursor};
use super::{
    DynamicEdge, DynamicEntityPage, DynamicEntityRow, DynamicFieldValue, DynamicNeighborhood,
    InspectCursor, InspectDenial, MAX_INSPECT_PAGE,
};
use crate::program::InstallableProgram;
use crate::session::{WorthQueryHostSession, WorthQuerySessionSnapshot};

/// The inspector of a session's branch, each call at its current commit.
pub struct SessionInspect<'call, 'home, P: InstallableProgram> {
    session: &'call WorthQueryHostSession<'home, P::Schema, P>,
}

/// The inspector of one pinned commit: every call reads exactly
/// [`WorthQuerySessionSnapshot::selected_commit`].
pub struct SnapshotInspect<'call, 'session, 'home, P: InstallableProgram> {
    snapshot: &'call WorthQuerySessionSnapshot<'session, 'home, P::Schema, P>,
}

impl<'home, P: InstallableProgram> WorthQueryHostSession<'home, P::Schema, P> {
    /// Inspect this session's branch as its principal is shown it.
    pub fn inspect(&self) -> SessionInspect<'_, 'home, P> {
        SessionInspect { session: self }
    }
}

impl<'session, 'home, P: InstallableProgram>
    WorthQuerySessionSnapshot<'session, 'home, P::Schema, P>
{
    /// Inspect the pinned commit as the session's principal is shown it now.
    pub fn inspect(&self) -> SnapshotInspect<'_, 'session, 'home, P> {
        SnapshotInspect { snapshot: self }
    }
}

impl<P: InstallableProgram> SessionInspect<'_, '_, P> {
    /// [`SnapshotInspect::entities`] at the branch's current commit.
    pub fn entities(
        &self,
        entity: &str,
        after: Option<&InspectCursor>,
        limit: NonZeroUsize,
    ) -> Result<DynamicEntityPage, InspectDenial> {
        let snapshot = self
            .session
            .pin_snapshot()
            .map_err(|cause| observation(&cause))?;
        snapshot.inspect().entities(entity, after, limit)
    }

    /// [`SnapshotInspect::neighborhood`] at the branch's current commit.
    pub fn neighborhood(
        &self,
        entity: &str,
        key: &str,
        limit: NonZeroUsize,
    ) -> Result<DynamicNeighborhood, InspectDenial> {
        let snapshot = self
            .session
            .pin_snapshot()
            .map_err(|cause| observation(&cause))?;
        snapshot.inspect().neighborhood(entity, key, limit)
    }
}

impl<P: InstallableProgram> SnapshotInspect<'_, '_, '_, P> {
    /// The shown records of `entity` after `after`, in key order, at most
    /// `limit` and never more than [`MAX_INSPECT_PAGE`].
    pub fn entities(
        &self,
        entity: &str,
        after: Option<&InspectCursor>,
        limit: NonZeroUsize,
    ) -> Result<DynamicEntityPage, InspectDenial> {
        let schema = schema_digest(self.snapshot);
        let after = after
            .map(|cursor| open_cursor(cursor, &schema, entity))
            .transpose()?;
        let limit = limit.get().min(MAX_INSPECT_PAGE);
        let (rows, more) = inspecting(self.snapshot, |inspector| {
            page(inspector, entity, after.as_deref(), limit)
        })?;
        self.charge(rows.len())?;
        let next_cursor = more
            .then(|| {
                rows.last()
                    .map(|row| seal_cursor(&schema, entity, &row.key))
            })
            .flatten();
        Ok(DynamicEntityPage {
            entity: entity.to_owned(),
            branch_name: self.branch_name(),
            rows,
            next_cursor,
        })
    }

    /// The shown relations of the shown record of `entity` keyed `key`. A record
    /// that is missing, of a kind withheld or not reached is `Unavailable` alike.
    pub fn neighborhood(
        &self,
        entity: &str,
        key: &str,
        limit: NonZeroUsize,
    ) -> Result<DynamicNeighborhood, InspectDenial> {
        let limit = limit.get().min(MAX_INSPECT_PAGE);
        let (mut outgoing, mut incoming) =
            inspecting(self.snapshot, |inspector| hood(inspector, entity, key))?;
        let truncated = outgoing.len() + incoming.len() > limit;
        outgoing.truncate(limit);
        incoming.truncate(limit - outgoing.len());
        self.charge(outgoing.len() + incoming.len())?;
        Ok(DynamicNeighborhood {
            entity: entity.to_owned(),
            key: key.to_owned(),
            outgoing,
            incoming,
            truncated,
        })
    }

    /// The caller is charged one unit of work per row or edge it is shown,
    /// and nothing for what it is not.
    fn charge(&self, shown: usize) -> Result<(), InspectDenial> {
        let policy = self.snapshot.session.policy();
        let ceiling = policy.accounting().and_then(|budget| budget.work_ceiling());
        match ceiling {
            Some(ceiling) if u64::try_from(shown).map_or(true, |shown| shown > ceiling) => {
                Err(InspectDenial::BudgetExceeded)
            }
            _ => Ok(()),
        }
    }

    fn branch_name(&self) -> String {
        let branch = self.snapshot.branch_identity();
        branch.name().as_str().to_owned()
    }
}

/// Up to `limit` shown rows after `after`, and whether another follows.
fn page<P: InstallableProgram>(
    inspector: &Inspector<'_, '_, '_, '_, P>,
    entity: &str,
    after: Option<&str>,
    limit: usize,
) -> Result<(Vec<DynamicEntityRow>, bool), InspectDenial> {
    let mut rows = Vec::new();
    let records = inspector.records(entity)?;
    let unread = records
        .iter()
        .filter(|(key, _)| after.is_none_or(|after| key.as_bytes() > after.as_bytes()));
    for (key, record) in unread {
        if !inspector.shows(record.target()) {
            continue;
        }
        if rows.len() == limit {
            return Ok((rows, true));
        }
        rows.push(DynamicEntityRow {
            entity: entity.to_owned(),
            key: key.clone(),
            fields: fields(inspector, record.fields()),
        });
    }
    Ok((rows, false))
}

/// Every shown edge of the shown record keyed `key`, each side in canonical
/// order.
fn hood<P: InstallableProgram>(
    inspector: &Inspector<'_, '_, '_, '_, P>,
    entity: &str,
    key: &str,
) -> Result<(Vec<DynamicEdge>, Vec<DynamicEdge>), InspectDenial> {
    let records = match inspector.records(entity) {
        Err(InspectDenial::DisclosureDenied) => return Err(InspectDenial::Unavailable),
        found => found?,
    };
    let record = records
        .iter()
        .find(|(shown, record)| shown == key && inspector.shows(record.target()))
        .map(|(_, record)| record)
        .ok_or(InspectDenial::Unavailable)?;
    let (mut outgoing, mut incoming) = (Vec::new(), Vec::new());
    for edge in inspector.edges(record)? {
        let Some(other) = inspector.name(&edge.other) else {
            continue;
        };
        let (here, there) = (
            (entity.to_owned(), key.to_owned()),
            (edge.other.entity().to_owned(), other),
        );
        let ((source_entity, source_key), (target_entity, target_key)) = match edge.outgoing {
            true => (here, there),
            false => (there, here),
        };
        let shown = DynamicEdge {
            relation: edge.relation,
            source_entity,
            source_key,
            target_entity,
            target_key,
            payload: fields(inspector, &edge.payload),
        };
        match edge.outgoing {
            true => outgoing.push(shown),
            false => incoming.push(shown),
        }
    }
    outgoing.sort();
    incoming.sort();
    Ok((outgoing, incoming))
}

fn fields<P: InstallableProgram>(
    inspector: &Inspector<'_, '_, '_, '_, P>,
    held: &[WorthQueryInspectedField],
) -> BTreeMap<(String, String), DynamicFieldValue> {
    held.iter()
        .map(|(aspect, field, value)| {
            let value = field_value(value, |target| inspector.name(target));
            ((aspect.clone(), field.clone()), value)
        })
        .collect()
}
