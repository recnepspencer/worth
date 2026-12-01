//! A derived graph recipe and its production partitioned count.
use super::{program::Bodies, schema::*};
use worth_query_decl::facade::{
    application_program::*, application_schema::*, WorthQueryAction, WorthQueryDerivedRelation,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

#[derive(WorthQueryDerivedRelation)]
#[worth_query(schema = BodySchema, id = "RelatedBodies", from = Body, to = Body, recipe = related)]
pub struct RelatedBodies;

fn related() -> ApplicationDerivedRelation<BodySchema, Body, Body> {
    let direct = || ApplicationDerivedRelation::relation(Touches::reference());
    ApplicationDerivedRelation::compose(Touches::reference(), Touches::reference())
        .union(direct().intersection(direct().reversed()))
        .without_self_edges()
}

#[derive(WorthQueryDerivedRelation)]
#[worth_query(schema = BodySchema, id = "LiveIntroductions", from = Body, to = Body, recipe = live_introductions)]
pub struct LiveIntroductions;

fn live_introductions() -> ApplicationDerivedRelation<BodySchema, Body, Body> {
    ApplicationDerivedRelation::ordered_events(
        PreviousBodyEvent::reference(),
        Touches::reference(),
        RetiresTouch::reference(),
    )
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BodySchema, context = Desk, namespace = BODIES, member, program, principal_only,
    input = CountInput, operation = CountOp, binding = CountBinding, delivery = Counted,
    result = CountValue, decision = u64,
    access(read_entities: [Body]; read_fields: [BodyRow::COL.id]; read_derived_relations: [RelatedBodies];)
)]
pub struct CountRelated {
    #[worth_query(scope = BodyRow::COL.id)]
    pub body: u64,
}

worth_query_decl::facade::worth_query_structured_value_binding!(pub CountValue for u64 {
    identity: "bodies.related-count.value.v1"
});

pub struct CountCollection;
pub struct CountComputation;
pub struct Contract;
pub struct Artifact;
pub struct Output;
pub struct Root;

impl ApplicationOutputPort<BodySchema, Bodies> for Output {
    type Value = CountValue;
    const IDENTITY: &'static str = "bodies.related-count.output";
}

impl ApplicationLocalityScope for Contract {
    const IDENTITY: &'static str = "bodies.related-count.locality";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Neighborhood;
}

impl ApplicationDerivedArtifact<BodySchema, Bodies> for Artifact {
    type Output = Output;
    type Locality = Contract;
    const IDENTITY: &'static str = "bodies.related-count.artifact";
    const RETENTION: ApplicationArtifactRetention = ApplicationArtifactRetention::Disposable;
    const SUCCESSION: ApplicationArtifactSuccession = ApplicationArtifactSuccession::Recompute;
    const REQUIRED: bool = true;
    const PRODUCER_FAMILY: &'static str = "bodies.related-count.producer";
    const DEPENDENCIES: &'static [ApplicationArtifactDependency] = &[];
    const REUSE_RULE: &'static str = "bodies.related-count.exact-facts";
    const STOPPED_OUTCOME: &'static str = "bodies.related-count.stopped";
}

impl ApplicationComputationInput for Root {
    type Value = WorthQueryInvariantEntityIdentity<BodySchema, Body>;
    const IDENTITY: &'static str = "bodies.related-count.root";
}

impl ApplicationComputationReuse for Contract {
    const IDENTITY: &'static str = Artifact::REUSE_RULE;
}

impl ApplicationComputationStopped for Contract {
    const IDENTITY: &'static str = Artifact::STOPPED_OUTCOME;
}

impl ApplicationManagedComputation<BodySchema, Bodies> for CountComputation {
    type Input = Root;
    type Output = Artifact;
    type Partition = ApplicationDerivedRelationCountPartition;
    type Reuse = Contract;
    type Stopped = Contract;
    type Execution = PartitionedComputation;
    const IDENTITY: &'static str = "bodies.related-count.computation";
}

impl ApplicationCollectionContributor for Contract {
    const IDENTITY: &'static str = "bodies.related-count.contributor";
}

impl ApplicationCollectionGrouping for Contract {
    const IDENTITY: &'static str = "bodies.related-count.grouping";
}

impl ApplicationCollectionMeasures for Contract {
    const IDENTITY: &'static str = "bodies.related-count.measure";
}

impl ApplicationCollectionLineage for Contract {
    const IDENTITY: &'static str = "bodies.related-count.lineage";
}

impl ApplicationCollectionCompleteness for Contract {
    type Value = u64;
    type Stopped = WorthQueryOperationBodyDenial;
    type Lineage = Contract;
    const IDENTITY: &'static str = "bodies.related-count.complete";
    fn check(_: &u64) -> Result<(), Self::Stopped> {
        Ok(())
    }
}

impl ApplicationDerivedCollection<BodySchema, Bodies> for CountCollection {
    type Computation = CountComputation;
    type Completeness = Contract;
    type Contributor = Contract;
    type Grouping = Contract;
    type Measures = Contract;
    type Lineage = Contract;
    const IDENTITY: &'static str = "bodies.related-count.collection";
    const APPLICABILITY: &'static str = "bodies.related-count.exact-root";
    const INCOMPLETE: ApplicationCollectionIncompletePosture =
        ApplicationCollectionIncompletePosture::RetainPending;
    const INCREMENTAL_UPDATE: &'static str = "bodies.related-count.physical-and-empty-adjacency";
}

type CountOwner = WorthQueryDerivedRelationCountOwner<
    BodySchema,
    Bodies,
    CountCollection,
    CountOp,
    RelatedBodies,
    Body,
    Body,
>;
pub struct CountHandler(
    WorthQueryInstalledPartitionedComputation<BodySchema, Bodies, CountComputation, CountOwner>,
);

pub(super) fn configure(
    setup: &mut WorthQueryApplicationContributionSetup<'_, BodySchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let count = setup.derived_relation_count::<Bodies, CountCollection, CountOp, _, _, _>(
        RelatedBodies::reference(),
    )?;
    setup.handler::<CountBinding, _>(CountHandler(count))
}

impl OperationHandler<BodySchema, CountBinding> for CountHandler {
    fn decide(
        &self,
        _: &CountRelated,
        _: &mut DecisionReader<'_, '_, '_, BodySchema, CountBinding>,
    ) -> Result<u64, HandlerFailure<WorthQueryOperationBodyDenial>> {
        unreachable!("the count runs through its prepared decision")
    }

    fn prepare_decision(
        &self,
        input: &CountRelated,
        reader: &mut DecisionReader<'_, '_, '_, BodySchema, CountBinding>,
    ) -> WorthQueryDecisionPlan<u64, WorthQueryOperationBodyDenial> {
        let prepared = reader
            .resolve_entity(BodyRow::COL.id, input.body)
            .and_then(|body| {
                self.0
                    .prepare(reader, &body)
                    .map_err(HandlerExecutionDenial::new)
            });
        match prepared {
            Ok(prepared) => prepared.into_decision_plan(|computed| {
                match computed.and_then(|run| run.complete()) {
                    Ok(count) => HandlerResult::Completed(count),
                    Err(cause) => {
                        HandlerResult::ExecutionDenied(HandlerExecutionDenial::new(cause))
                    }
                }
            }),
            Err(cause) => WorthQueryDecisionPlan::immediate(HandlerResult::ExecutionDenied(cause)),
        }
    }

    fn build_candidate(
        &self,
        _: &CountRelated,
        count: u64,
        _: &mut CandidateWriter<'_, BodySchema, CountBinding>,
    ) -> Result<u64, HandlerFailure<WorthQueryOperationBodyDenial>> {
        Ok(count)
    }
}
