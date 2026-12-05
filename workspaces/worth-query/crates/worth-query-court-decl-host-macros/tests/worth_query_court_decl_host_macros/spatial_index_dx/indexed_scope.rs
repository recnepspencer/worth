//! A commit rule that discovers its neighborhood through the spatial Source.
mod refusals;

use super::schema::*;
use std::cell::RefCell;
use worth_query_decl::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationManagedIndexColdSource},
    application_schema::*,
};
use worth_query_host::facade::{application_invariants::*, ordered_index::WorthQueryBox3DF64};

pub struct IndexedScope;

impl ApplicationInvariantMarkerIdentity<SpatialSchema> for IndexedScope {
    const IDENTIFIER: &'static str = "indexed-edge-neighborhood";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

#[derive(Clone, Copy)]
enum Read {
    Unchanged,
    Inserted,
    RefinedAway,
    StoreIndex,
    Unprepared,
    UndeclaredIndex,
    UndeclaredSourceKind,
}

type OtherIndex = WorthQueryPreparedInvariantManagedIndex<SpatialSchema, EdgeBoxes>;
type Entity<E> = WorthQueryApplicationInvariantEntity<SpatialSchema, E>;
type PreparedIndex = WorthQueryPreparedInvariantManagedIndex<SpatialSchema, EdgeBounds>;
type View<'a> = WorthQueryApplicationInvariantReadView<'a, SpatialSchema>;
type Hit = (Entity<Edge>, EdgeView);

#[derive(Default)]
struct Probe {
    read: Option<Read>,
    other_index: Option<OtherIndex>,
    evaluated: bool,
}

thread_local! {
    static PROBE: RefCell<Probe> = RefCell::default();
}

fn read() -> Option<Read> {
    PROBE.with_borrow(|probe| probe.read)
}

fn probe_case(read: Read) -> ProbeGuard {
    PROBE.with_borrow_mut(|probe| probe.read = Some(read));
    ProbeGuard
}

struct ProbeGuard;
impl Drop for ProbeGuard {
    fn drop(&mut self) {
        PROBE.with_borrow_mut(|probe| *probe = Probe::default());
    }
}

pub(super) fn record_other_index(
    retain: impl FnOnce() -> Result<OtherIndex, WorthQueryApplicationInvariantError>,
) -> Result<(), WorthQueryApplicationInvariantError> {
    if matches!(read(), Some(Read::StoreIndex)) {
        let index = retain()?;
        PROBE.with_borrow_mut(|probe| probe.other_index = Some(index));
    }
    Ok(())
}

pub(super) fn definition() -> ApplicationInvariantDefinition<SpatialSchema, IndexedScope> {
    let closure = [
        ApplicationInvariantScopeTarget::Entity("Model".into()),
        ApplicationInvariantScopeTarget::Entity("Edge".into()),
        ApplicationInvariantScopeTarget::Relation("ModelEdges".into()),
    ];
    let reads = closure
        .iter()
        .filter(|target| {
            **target != ApplicationInvariantScopeTarget::Entity("Edge".into())
                || !matches!(read(), Some(Read::UndeclaredSourceKind))
        })
        .cloned();
    ApplicationInvariantDefinition::new(
        IndexedScope::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            reads,
            closure.clone(),
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
    .managed_index_source(EdgeBounds::reference())
    .managed_index_cold_sources(ApplicationManagedIndexColdSource::AdmitRebuild)
}

pub struct Rule {
    index: WorthQueryApplicationInvariantManagedIndexBinding<SpatialSchema, EdgeBounds>,
    edge: WorthQueryApplicationInvariantEntityBinding<SpatialSchema, Edge>,
    edge_id: WorthQueryApplicationInvariantFieldBinding<SpatialSchema, Edge, u64>,
    model_id: WorthQueryApplicationInvariantFieldBinding<SpatialSchema, Model, String>,
    incidence:
        WorthQueryApplicationInvariantRelationBinding<SpatialSchema, ModelEdges, Model, Edge>,
}

pub(super) fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, SpatialSchema>,
) -> Result<Rule, String> {
    Ok(Rule {
        index: resolver
            .typed_managed_index(EdgeBounds::reference())
            .ok_or("edge bounds")?,
        edge: resolver.typed_entity(Edge::reference()).ok_or("edge")?,
        edge_id: resolver
            .typed_field(EdgeRow::COL.edge_id)
            .ok_or("edge key")?,
        model_id: resolver
            .typed_field(ModelRow::COL.model_id)
            .ok_or("model key")?,
        incidence: resolver
            .typed_relation(ModelEdges::reference())
            .ok_or("model edges")?,
    })
}

pub struct Scope {
    read: Read,
    index: PreparedIndex,
    before: Vec<Hit>,
    after: Vec<Hit>,
}

impl WorthQueryApplicationInvariantRule<SpatialSchema> for Rule {
    type Scope = Option<Scope>;
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, SpatialSchema>,
    ) -> Result<Self::Scope, WorthQueryApplicationInvariantError> {
        let Some(read) = read() else { return Ok(None) };
        if matches!(read, Read::StoreIndex) {
            return Ok(None);
        }
        if matches!(read, Read::UndeclaredIndex) {
            let index = PROBE
                .with_borrow_mut(|probe| probe.other_index.take())
                .expect("the fold rule prepared its declared index");
            planner.managed_index(&index)?.proposed().query(&near())?;
            panic!("a query opened an index declared by a different rule");
        }
        let index = planner.retain_managed_index(&self.index)?;
        let pair = if matches!(read, Read::RefinedAway) {
            planner.refined_managed_index(&index)?
        } else {
            planner.managed_index(&index)?
        };
        let before = pair.committed().query_entities(&self.edge, &near())?;
        let after = pair.proposed().query_entities(&self.edge, &near())?;
        self.assert_neighborhood(&planner.committed(), &before, &[1])?;
        self.assert_neighborhood(&planner.proposed(), &after, expected_after(read))?;
        Ok(Some(Scope {
            read,
            index,
            before,
            after,
        }))
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, SpatialSchema>,
        scope: &Self::Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        let Some(scope) = scope else {
            return Ok(WorthQueryApplicationInvariantVerdict::Pass);
        };
        self.assert_neighborhood(&context.committed(), &scope.before, &[1])?;
        self.assert_neighborhood(
            &context.proposed(),
            &scope.after,
            expected_after(scope.read),
        )?;
        let pair = if matches!(scope.read, Read::RefinedAway) {
            context.refined_managed_index(&scope.index)?
        } else {
            context.managed_index(&scope.index)?
        };
        let proposed = pair.proposed();
        let hits = proposed.query_entities(&self.edge, &near())?;
        assert!(hits
            .iter()
            .map(|(entity, _)| entity.entity_id())
            .eq(scope.after.iter().map(|(entity, _)| entity.entity_id())));
        self.assert_neighborhood(&context.proposed(), &hits, expected_after(scope.read))?;
        if matches!(scope.read, Read::Unprepared) {
            // This is another already-committed, unchanged row. The index can
            // find it, but preparation only admitted the near neighborhood.
            let far = WorthQueryBox3DF64::from_f64([25.0; 3], [26.0; 3]);
            assert_eq!(
                proposed
                    .query(&far)?
                    .iter()
                    .map(|row| row.id)
                    .collect::<Vec<_>>(),
                [10]
            );
            proposed.query_entities(&self.edge, &far)?;
            panic!("evaluation widened the frozen scope");
        }
        PROBE.with_borrow_mut(|probe| probe.evaluated = true);
        Ok(WorthQueryApplicationInvariantVerdict::Pass)
    }
}

impl Rule {
    fn assert_neighborhood(
        &self,
        view: &View<'_>,
        hits: &[Hit],
        expected: &[u64],
    ) -> Result<(), WorthQueryInvariantAccessDenial> {
        assert!(hits
            .windows(2)
            .all(|pair| pair[0].0.entity_id() < pair[1].0.entity_id()));
        let mut keys = Vec::new();
        for (edge, row) in hits {
            assert_eq!(view.field(&self.edge_id, edge)?, Some(row.id));
            let links = view.relations_to(&self.incidence, edge)?;
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].to().entity_id(), edge.entity_id());
            assert_eq!(
                view.field(&self.model_id, links[0].from())?.as_deref(),
                Some(MODEL)
            );
            keys.push(row.id);
        }
        keys.sort_unstable();
        assert_eq!(keys, expected);
        Ok(())
    }
}

fn expected_after(read: Read) -> &'static [u64] {
    match read {
        Read::Inserted => &[1, 2],
        Read::RefinedAway => &[],
        _ => &[1],
    }
}

fn near() -> WorthQueryBox3DF64 {
    WorthQueryBox3DF64::from_f64([0.0; 3], [1.0; 3])
}

fn seeds(non_matches: u64) -> super::Edges {
    std::iter::once((1, [0.0; 3], [1.0; 3]))
        .chain((0..non_matches).map(|ordinal| {
            let min = 25.0 + ordinal as f64 * 2.0;
            (10 + ordinal, [min; 3], [min + 1.0; 3])
        }))
        .collect()
}

#[test]
fn preparation_observes_the_committed_root_and_the_proposed_insertion() {
    let studio = super::Studio3D::new(seeds(10));
    let _probe = probe_case(Read::Inserted);
    studio
        .session()
        .run(super::add(2, [0.5; 3], [1.5; 3], None))
        .unwrap();
    assert!(PROBE.with_borrow(|probe| probe.evaluated));
}

#[test]
fn refined_preparation_sees_an_edge_leave_the_matching_region() {
    let studio = super::Studio3D::new(seeds(10));
    let _probe = probe_case(Read::RefinedAway);
    studio
        .session()
        .run(CurveEdge {
            id: 1,
            radius: Some(super::CanonicalF64::from_f64(0.5)),
        })
        .unwrap();
    assert!(PROBE.with_borrow(|probe| probe.evaluated));
}

pub(crate) fn unchanged_neighbor_work(non_matches: u64, query: bool) -> u64 {
    let studio = super::Studio3D::new(seeds(non_matches));
    let _probe = query.then(|| probe_case(Read::Unchanged));
    studio
        .session()
        .run(SurveyModel {
            model: MODEL.into(),
            first: 1,
            last: 1,
        })
        .unwrap()
        .receipt()
        .mutation_work()
        .unwrap()
        .invariant_work_units()
}
