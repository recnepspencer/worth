//! The records a merge touches that a principal's relationship-based reach
//! governs, each with the key it is reached by.
//!
//! The program names which kinds of record a reach covers and by which unique
//! column. Whether a principal reaches one record is the host's question to ask;
//! this only finds the records and reads their keys.
use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_merge_algebra::rebac_merge_gate::{
    check_subject_reach, unreached_subjects, SubjectReach,
};
use worth_query_declaration::facade::application_schema::fragment::{
    ColumnIdentity, RecordSelection,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::{EntityId, KindId, RelationId};
use worth_runtime_world::facade::ProductBranchObservation;

use super::disclosure::{Projection, WorthQueryAdmittedDisclosure};
use super::policies::FieldRef;
use super::records::{CommitRecords, EntityState};
use super::regions::{CommitTouches, MergeRegions, TouchReader, TouchedRecords};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

/// A kind of record a reach covers, and the unique column it is reached by.
#[derive(Clone, Copy)]
pub struct WorthQueryReachKey(ColumnIdentity);

impl WorthQueryReachKey {
    pub fn of<Key: RecordSelection>(key: Key) -> Self {
        Self(key.identity())
    }
}

/// Which side's commits since the merge bases count as touching.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryTouchingSides {
    /// Both: what a diff or preview shows.
    Both,
    /// The source: what a merge lands.
    Source,
}

/// One touched record a reach covers.
#[derive(Clone, Debug)]
pub struct WorthQueryTouchedSubject {
    reach: usize,
    key: AspectValue,
    id: EntityId,
}

impl WorthQueryTouchedSubject {
    /// The position of the reach that covers it, among those asked about.
    pub const fn reach(&self) -> usize {
        self.reach
    }

    /// Its key, as the side that holds it stores it.
    pub const fn key(&self) -> &AspectValue {
        &self.key
    }
}

/// Every touched record a reach covers, and how many no reach does.
#[derive(Clone, Debug, Default)]
pub struct WorthQueryTouchedSubjects {
    subjects: Vec<WorthQueryTouchedSubject>,
    uncovered: usize,
}

impl WorthQueryTouchedSubjects {
    pub fn subjects(&self) -> &[WorthQueryTouchedSubject] {
        &self.subjects
    }

    /// Touched records of a kind no reach covers, workflow records among them,
    /// records whose key is absent, and relations joining any such record.
    /// Nobody reaches them.
    pub const fn uncovered(&self) -> usize {
        self.uncovered
    }

    /// Whether a principal that reaches the subjects `reached` marks, one verdict
    /// each in order, reaches every touched record. One no reach covers is
    /// reached by nobody.
    pub fn within_reach(&self, reached: &[bool]) -> bool {
        let mut verdicts = reached.to_vec();
        verdicts.resize(self.subjects.len(), false);
        verdicts.extend(std::iter::repeat_n(false, self.uncovered));
        check_subject_reach(&verdicts) == SubjectReach::WithinReach
    }
}

impl WorthQueryAdmittedDisclosure {
    /// The same disclosure without the touched subjects `reached` does not mark,
    /// one verdict each in order, nor any relation that joins one of them. A
    /// disclosure of the whole product is unchanged.
    pub fn beyond_reach(self, touched: &WorthQueryTouchedSubjects, reached: &[bool]) -> Self {
        let mut verdicts = reached.to_vec();
        verdicts.resize(touched.subjects.len(), false);
        let unreached = unreached_subjects(&verdicts);
        let withheld = unreached.iter().map(|at| touched.subjects[*at].id);
        Self(self.0.withholding(withheld))
    }
}

/// The records the commits of `sides` since every merge base touched, as far as
/// `shown` shows their touches, that `reaches` cover. A record no side holds
/// changed nothing and is not one.
///
/// Complexity: O(touches of the ranges + touched records).
pub fn touched_subjects<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    execution: &ExecutionRequest<'_, '_>,
    shown: &WorthQueryAdmittedDisclosure,
    reaches: &[WorthQueryReachKey],
    (target, source): (&ProductBranchObservation, &ProductBranchObservation),
    sides: WorthQueryTouchingSides,
) -> Result<WorthQueryTouchedSubjects, Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let graph = provider.graph_ref();
    let layout = graph.layout_ref();
    let keys = reaches
        .iter()
        .map(|reach| reach_column(&layout, &reach.0))
        .collect::<Result<Vec<_>, _>>()?;
    let port = home_world_ports(application).branch_port();
    let regions = MergeRegions::find(&port, execution, target, source)?;
    graph.with_runtime(execution, |runtime| {
        let reader = TouchReader {
            runtime,
            execution,
            layout: &layout,
            shown: &shown.0,
        };
        let mut read = CommitTouches::default();
        let mut touched = TouchedRecords::default();
        let target_ranges = match sides {
            WorthQueryTouchingSides::Both => regions.target_ranges(),
            WorthQueryTouchingSides::Source => &[],
        };
        for range in target_ranges.iter().chain(regions.source_ranges()) {
            touched.extend(&read.read(reader, range)?);
        }
        let mut heads = vec![
            target.basis().relational_basis(),
            source.basis().relational_basis(),
        ];
        heads.extend(regions.bases().map(|base| base.basis().relational_basis()));
        let views = heads
            .into_iter()
            .map(|basis| CommitRecords::open(runtime, execution, &Projection::Whole, basis))
            .collect::<Result<Vec<_>, _>>()?;
        Covered {
            keys: &keys,
            views: &views,
        }
        .subjects(&touched)
    })
}

/// A reach's key column, as the installed layout names it.
fn reach_column(
    layout: &WorthQueryPrimaryGraphLayout,
    column: &ColumnIdentity,
) -> Result<(KindId, FieldRef), Denial> {
    let missing = || Denial::ScopeNotInstalled {
        name: column.field().to_owned(),
    };
    let field = layout
        .field(column.entity(), column.aspect(), column.field())
        .ok_or_else(missing)?;
    let key = FieldRef::of(&field.locator).ok_or_else(missing)?;
    Ok((field.entity_kind, key))
}

/// The reaches asked about, over every side a touched record may be held on.
struct Covered<'k, 'v, 'a> {
    keys: &'k [(KindId, FieldRef)],
    views: &'v [CommitRecords<'a>],
}

impl Covered<'_, '_, '_> {
    fn subjects(&self, touched: &TouchedRecords) -> Result<WorthQueryTouchedSubjects, Denial> {
        let mut found = BTreeMap::new();
        let mut uncovered = touched.workflow_entities.len() + touched.workflow_relations.len();
        for entity in &touched.entities {
            if !self.note(*entity, &mut found)? {
                uncovered += 1;
            }
        }
        for relation in &touched.relations {
            let Some(held) = self.relation(*relation)? else {
                continue;
            };
            // A relation is shown where every covered record it joins is reached,
            // and landed only where both records it joins are covered: a link to
            // a record no reach covers changes what lies outside every reach.
            let from = self.note(held.0, &mut found)?;
            let to = self.note(held.1, &mut found)?;
            if !from || !to {
                uncovered += 1;
            }
        }
        Ok(WorthQueryTouchedSubjects {
            subjects: found.into_values().collect(),
            uncovered,
        })
    }

    /// Note `entity` where a reach covers it. `false` is a record no reach covers,
    /// or whose key is absent; a record no side holds is noted as neither.
    fn note(
        &self,
        entity: EntityId,
        found: &mut BTreeMap<EntityId, WorthQueryTouchedSubject>,
    ) -> Result<bool, Denial> {
        if found.contains_key(&entity) {
            return Ok(true);
        }
        let Some(held) = self.entity(entity)? else {
            return Ok(true);
        };
        let covering = self.keys.iter().position(|(kind, _)| *kind == held.kind);
        let Some(reach) = covering else {
            return Ok(false);
        };
        let Some(key) = held.fields.get(&self.keys[reach].1) else {
            return Ok(false);
        };
        let subject = WorthQueryTouchedSubject {
            reach,
            key: key.clone(),
            id: entity,
        };
        found.insert(entity, subject);
        Ok(true)
    }

    fn entity(&self, id: EntityId) -> Result<Option<EntityState>, Denial> {
        for view in self.views {
            if let Some(held) = view.entity(id)? {
                return Ok(Some(held));
            }
        }
        Ok(None)
    }

    fn relation(&self, id: RelationId) -> Result<Option<(EntityId, EntityId)>, Denial> {
        for view in self.views {
            if let Some(held) = view.relation(id)? {
                return Ok(Some((held.from, held.to)));
            }
        }
        Ok(None)
    }
}
