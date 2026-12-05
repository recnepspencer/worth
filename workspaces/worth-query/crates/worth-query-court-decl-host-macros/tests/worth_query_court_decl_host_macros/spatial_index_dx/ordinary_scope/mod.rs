//! A touched-footprint invariant reads spatial indexes by observed model.
mod courts;
mod realization;
pub use realization::*;

use super::schema::*;
use std::{cell::RefCell, collections::BTreeMap};
use worth_query_decl::facade::{
    application_query::{ApplicationManagedIndexBinding, ApplicationManagedIndexColdSource},
    application_schema::*,
};
use worth_query_host::facade::{application_invariants::*, ordered_index::WorthQueryBox3DF64};

pub struct RealizationIntegrity;
impl ApplicationInvariantMarkerIdentity<SpatialSchema> for RealizationIntegrity {
    const IDENTIFIER: &'static str = "realization-integrity";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

type Entity<E> = WorthQueryApplicationInvariantEntity<SpatialSchema, E>;
type Binding<E> = WorthQueryApplicationInvariantEntityBinding<SpatialSchema, E>;
type Field<E, V> = WorthQueryApplicationInvariantFieldBinding<SpatialSchema, E, V>;
type Relation<R, F, T> = WorthQueryApplicationInvariantRelationBinding<SpatialSchema, R, F, T>;
type Prepared<I> = WorthQueryPreparedInvariantManagedIndex<SpatialSchema, I>;
type View<'a> = WorthQueryApplicationInvariantReadView<'a, SpatialSchema>;

#[derive(Default)]
struct Observed {
    case: Option<Case>,
    omit_source_kind: bool,
    foreign: Option<Prepared<EdgeBoxes>>,
    foreign_scope: Option<Entity<Model>>,
    evaluated: Vec<(String, Vec<u64>, Vec<u64>)>,
    evaluation_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Read,
    UndeclaredDuringPreparation,
    UndeclaredDuringEvaluation,
    UnpreparedScope,
    UnpreparedHit,
}
thread_local! {
    static OBSERVED: RefCell<Observed> = RefCell::default();
}

fn case() -> Option<Case> {
    OBSERVED.with_borrow(|observed| observed.case)
}

pub(super) fn record_foreign_index(
    retain: impl FnOnce() -> Result<Prepared<EdgeBoxes>, WorthQueryApplicationInvariantError>,
) -> Result<(), WorthQueryApplicationInvariantError> {
    if matches!(
        case(),
        Some(Case::UndeclaredDuringPreparation | Case::UndeclaredDuringEvaluation)
    ) {
        let index = retain()?;
        OBSERVED.with_borrow_mut(|observed| observed.foreign = Some(index));
    }
    Ok(())
}

pub(super) fn record_foreign_scope(
    observe: impl FnOnce() -> Result<Entity<Model>, WorthQueryApplicationInvariantError>,
) -> Result<(), WorthQueryApplicationInvariantError> {
    if case() == Some(Case::UnpreparedScope) {
        let scope = observe()?;
        OBSERVED.with_borrow_mut(|observed| observed.foreign_scope = Some(scope));
    }
    Ok(())
}

pub fn definition() -> ApplicationInvariantDefinition<SpatialSchema, RealizationIntegrity> {
    use ApplicationInvariantScopeTarget as Target;
    let reads = [
        Target::entity::<Realization>(),
        Target::entity::<Model>(),
        Target::entity::<Edge>(),
        Target::relation::<RealizationModels>(),
        Target::relation::<ModelEdges>(),
    ]
    .into_iter()
    .filter(|kind| {
        !OBSERVED.with_borrow(|observed| observed.omit_source_kind)
            || *kind != Target::entity::<Edge>()
    });
    ApplicationInvariantDefinition::new(
        RealizationIntegrity::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            reads,
            [
                Target::entity::<Realization>(),
                Target::entity::<Model>(),
                Target::relation::<ModelEdges>(),
            ],
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
    .managed_index_read(RealizationBounds::reference())
    .managed_index_cold_sources(ApplicationManagedIndexColdSource::AdmitRebuild)
}

pub struct Rule {
    index: WorthQueryApplicationInvariantManagedIndexBinding<SpatialSchema, RealizationBounds>,
    model: Binding<Model>,
    edge: Binding<Edge>,
    edge_id: Field<Edge, u64>,
    model_id: Field<Model, String>,
    body_kind: Field<Realization, String>,
    owning_model: Relation<ModelEdges, Model, Edge>,
    models: Relation<RealizationModels, Realization, Model>,
}

pub fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, SpatialSchema>,
) -> Result<Rule, String> {
    assert!(resolver
        .typed_managed_index(EdgeBoxes::reference())
        .is_none());
    Ok(Rule {
        index: resolver
            .typed_managed_index(RealizationBounds::reference())
            .ok_or("edge bounds")?,
        model: resolver.typed_entity(Model::reference()).ok_or("model")?,
        edge: resolver.typed_entity(Edge::reference()).ok_or("edge")?,
        edge_id: resolver
            .typed_field(EdgeRow::COL.edge_id)
            .ok_or("edge id")?,
        model_id: resolver
            .typed_field(ModelRow::COL.model_id)
            .ok_or("model id")?,
        body_kind: resolver
            .typed_field(RealizationRow::COL.body_kind)
            .ok_or("body kind")?,
        owning_model: resolver
            .typed_relation(ModelEdges::reference())
            .ok_or("edge owner")?,
        models: resolver
            .typed_relation(RealizationModels::reference())
            .ok_or("realized models")?,
    })
}

pub struct Scope {
    realizations: Vec<Entity<Realization>>,
    indexes: Vec<(String, Prepared<RealizationBounds>, Vec<u64>, Vec<u64>)>,
}

impl WorthQueryApplicationInvariantRule<SpatialSchema> for Rule {
    type Scope = Scope;
    type Refusal = ();
    type RefusalBinding = WorthQueryEmptyInvariantRefusal;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, SpatialSchema>,
    ) -> Result<Scope, WorthQueryApplicationInvariantError> {
        let view = planner.proposed();
        let realizations = view.touched_entities(&self.body_kind)?;
        for realization in &realizations {
            view.field(&self.body_kind, realization)?;
        }
        let mut indexes = Vec::new();
        if case() == Some(Case::UndeclaredDuringPreparation) {
            planner.managed_index(&foreign()).map(|_| ())?;
            panic!("preparation accepted another rule's index");
        }
        if case() == Some(Case::UnpreparedScope) {
            let scope = OBSERVED.with_borrow_mut(|observed| observed.foreign_scope.take().unwrap());
            planner.retain_managed_index_at(&self.index, &scope)?;
            panic!("preparation accepted a scope it did not observe");
        }
        if case().is_some() {
            let mut models = BTreeMap::new();
            for realization in &realizations {
                for link in view.relations_from(&self.models, realization)? {
                    models.insert(link.to().entity_id(), link.to().clone());
                }
            }
            for model in view.touched_entities_of(&self.model)? {
                models.insert(model.entity_id(), model);
            }
            for model in models.into_values() {
                let name = view.field(&self.model_id, &model)?.unwrap();
                let index = planner.retain_managed_index_at(&self.index, &model)?;
                let pair = planner.managed_index(&index)?;
                let before = self.read(&planner.committed(), pair.committed(), &name)?;
                let after = self.read(&view, pair.proposed(), &name)?;
                indexes.push((name, index, before, after));
            }
        }
        Ok(Scope {
            realizations,
            indexes,
        })
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, SpatialSchema>,
        scope: &Scope,
    ) -> Result<WorthQueryApplicationInvariantVerdict<()>, WorthQueryApplicationInvariantError>
    {
        use WorthQueryApplicationInvariantVerdict::{Pass, Violation};
        let view = context.proposed();
        for realization in &scope.realizations {
            if view.field(&self.body_kind, realization)?.is_none() {
                return Ok(Violation(()));
            }
        }
        if case() == Some(Case::UndeclaredDuringEvaluation) {
            context.managed_index(&foreign()).map(|_| ())?;
            panic!("evaluation accepted another rule's index");
        }
        if !scope.indexes.is_empty() {
            OBSERVED.with_borrow_mut(|observed| observed.evaluation_count += 1);
        }
        for (name, index, expected_before, expected_after) in &scope.indexes {
            let pair = context.managed_index(index)?;
            let before = self.read(&context.committed(), pair.committed(), name)?;
            let after = self.read(&view, pair.proposed(), name)?;
            assert_eq!((&before, &after), (expected_before, expected_after));
            if case() == Some(Case::UnpreparedHit) {
                let far = WorthQueryBox3DF64::from_f64([25.0; 3], [26.0; 3]);
                pair.proposed().query_entities(&self.edge, &far)?;
                panic!("evaluation admitted a new hit");
            }
            OBSERVED.with_borrow_mut(|o| o.evaluated.push((name.clone(), before, after)));
        }
        Ok(Pass)
    }
}

impl Rule {
    fn read(
        &self,
        view: &View<'_>,
        read: WorthQueryInvariantManagedIndexRead<'_, '_, SpatialSchema, RealizationBounds>,
        name: &str,
    ) -> Result<Vec<u64>, WorthQueryApplicationInvariantError> {
        let near = WorthQueryBox3DF64::from_f64([0.0; 3], [1.0; 3]);
        let hits = read.query_entities(&self.edge, &near)?;
        assert!(hits
            .windows(2)
            .all(|hits| hits[0].0.entity_id() < hits[1].0.entity_id()));
        hits.into_iter()
            .map(|(edge, row)| {
                assert_eq!(view.field(&self.edge_id, &edge)?, Some(row.id));
                let owners = view.relations_to(&self.owning_model, &edge)?;
                assert_eq!(owners.len(), 1);
                assert_eq!(
                    view.field(&self.model_id, owners[0].from())?.as_deref(),
                    Some(name)
                );
                Ok(row.id)
            })
            .collect()
    }
}

fn foreign() -> Prepared<EdgeBoxes> {
    OBSERVED.with_borrow_mut(|observed| observed.foreign.take().unwrap())
}
