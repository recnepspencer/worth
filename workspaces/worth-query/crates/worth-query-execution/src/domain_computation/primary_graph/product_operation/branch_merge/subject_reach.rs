//! The records a merge touches that a principal's relationship-based reach
//! governs, each with the key it is reached by.
//!
//! The program names which kinds of record a reach covers and by which unique
//! column. Whether a principal reaches one record is the host's question to ask;
//! this only finds the records and reads their keys.
use std::collections::BTreeSet;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::AspectValue;
use worth_merge_algebra::rebac_merge_gate::{
    check_subject_reach, unreached_subjects, SubjectReach,
};
use worth_query_declaration::facade::application_schema::fragment::{
    ColumnIdentity, RecordSelection,
};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::{EntityId, KindId};
use worth_runtime_world::facade::ProductBranchObservation;

use super::derived_touches::{DerivedTouches, FreshFamilies};
use super::disclosure::{Projection, WorthQueryAdmittedDisclosure};
use super::emergency_elevation::ElevationKinds;
use super::policies::FieldRef;
use super::records::CommitRecords;
use super::regions::{CommitTouches, MergeRegions, TouchReader, TouchedRecords};

use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::home_world_management::home_world_ports;
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryGraphLayout;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

mod covered;
use covered::Covered;

/// A kind of record a reach covers, and the unique column it is reached by.
#[derive(Clone, Copy)]
pub struct WorthQueryReachKey(ColumnIdentity);

impl WorthQueryReachKey {
    pub fn of<Key: RecordSelection>(key: Key) -> Self {
        Self(key.identity())
    }

    pub(super) const fn column(&self) -> &ColumnIdentity {
        &self.0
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

/// Every touched record a reach covers, under every key some side holds it by,
/// and how many no reach does.
#[derive(Clone, Debug, Default)]
pub struct WorthQueryTouchedSubjects {
    subjects: Vec<WorthQueryTouchedSubject>,
    uncovered: usize,
    /// Covered records some side holds without their key.
    keyless: BTreeSet<EntityId>,
    /// Every kind a reach covers.
    covered: BTreeSet<KindId>,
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
    /// The same disclosure, showing of a covered kind only the touched records
    /// reached under every key they are held by, one verdict per subject in order,
    /// and the relations between them. Every other record of a covered kind,
    /// touched or not, keyless or unreached, is as if it did not exist. A
    /// disclosure of the whole product is unchanged.
    pub fn beyond_reach(self, touched: &WorthQueryTouchedSubjects, reached: &[bool]) -> Self {
        let mut verdicts = reached.to_vec();
        verdicts.resize(touched.subjects.len(), false);
        let unreached: BTreeSet<EntityId> = unreached_subjects(&verdicts)
            .into_iter()
            .map(|at| touched.subjects[at].id)
            .collect();
        let allowed = (touched.subjects.iter())
            .map(|subject| subject.id)
            .filter(|id| !unreached.contains(id) && !touched.keyless.contains(id))
            .collect();
        Self(self.0.within_reach(touched.covered.clone(), allowed))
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
    let elevation = ElevationKinds::installed(application);
    let fresh = FreshFamilies::installed(application);
    graph.with_runtime(execution, |runtime| {
        let reader = TouchReader {
            runtime,
            execution,
            layout: &layout,
            shown: &shown.0,
            elevation: &elevation,
            guard_transfer: false,
            derived: DerivedTouches::SetAside(&fresh),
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
        let group_writes = if matches!(sides, WorthQueryTouchingSides::Source)
            && shown.0.is_whole()
            && layout.declares_persistent_names()
        {
            super::naming::expand_source_reach(
                runtime,
                execution,
                (target, source),
                (&regions, DerivedTouches::SetAside(&fresh)),
                &mut touched,
            )?
        } else {
            false
        };
        let mut heads = vec![
            target.basis().relational_basis(),
            source.basis().relational_basis(),
        ];
        heads.extend(regions.bases().map(|base| base.basis().relational_basis()));
        let views = heads
            .into_iter()
            .map(|basis| {
                CommitRecords::open(runtime, execution, &Projection::Whole, &elevation, basis)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut coverage = Covered {
            keys: &keys,
            views: &views,
        }
        .subjects(&touched)?;
        coverage.uncovered += usize::from(group_writes);
        Ok(coverage)
    })
}

/// A reach's key column, as the installed layout names it.
pub(super) fn reach_column(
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
