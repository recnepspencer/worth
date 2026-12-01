//! A partitioned report with one partition per related body, joined in an order
//! no worker schedule may disturb.
use super::{derived_graph::*, program::Bodies, schema::*};
use worth_query_decl::facade::{
    application_program::*, application_schema::*, worth_query_structured_value_binding,
    WorthQueryAction,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BodySchema, context = Desk, namespace = BODIES, member, program, principal_only,
    input = ReportInput, operation = ReportOp, binding = ReportBinding, delivery = Reported,
    result = ReportValue, decision = String,
    access(
        read_entities: [Body];
        read_fields: [BodyRow::COL.id, BodyRow::COL.size];
        read_relations: [Touches];
        read_derived_relations: [RelatedBodies];
    )
)]
pub struct ReportTouches {
    #[worth_query(scope = BodyRow::COL.id)]
    pub body: u64,
}

worth_query_structured_value_binding!(pub ReportValue for String {
    identity: "bodies.touch-report.value.v1"
});

pub struct ReportComputation;
pub struct ReportArtifact;
pub struct ReportOutput;
pub struct ReportContract;

impl ApplicationOutputPort<BodySchema, Bodies> for ReportOutput {
    type Value = ReportValue;
    const IDENTITY: &'static str = "bodies.touch-report.output";
}

impl ApplicationDerivedArtifact<BodySchema, Bodies> for ReportArtifact {
    type Output = ReportOutput;
    type Locality = Contract;
    const IDENTITY: &'static str = "bodies.touch-report.artifact";
    const RETENTION: ApplicationArtifactRetention = ApplicationArtifactRetention::Disposable;
    const SUCCESSION: ApplicationArtifactSuccession = ApplicationArtifactSuccession::Recompute;
    const REQUIRED: bool = true;
    const PRODUCER_FAMILY: &'static str = "bodies.touch-report.producer";
    const DEPENDENCIES: &'static [ApplicationArtifactDependency] = &[];
    const REUSE_RULE: &'static str = "bodies.touch-report.exact-facts";
    const STOPPED_OUTCOME: &'static str = "bodies.touch-report.stopped";
}

impl ApplicationComputationReuse for ReportContract {
    const IDENTITY: &'static str = ReportArtifact::REUSE_RULE;
}

impl ApplicationComputationStopped for ReportContract {
    const IDENTITY: &'static str = ReportArtifact::STOPPED_OUTCOME;
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct BodyKey(u64);

impl ApplicationComputationPartition for BodyKey {
    const IDENTITY: &'static str = "bodies.touch-report.body";
}

impl ApplicationManagedComputation<BodySchema, Bodies> for ReportComputation {
    type Input = Root;
    type Output = ReportArtifact;
    type Partition = BodyKey;
    type Reuse = ReportContract;
    type Stopped = ReportContract;
    type Execution = PartitionedComputation;
    const IDENTITY: &'static str = "bodies.touch-report.computation";
}

type Identity = WorthQueryInvariantEntityIdentity<BodySchema, Body>;
type Reader<'a, 'b, 'c> = WorthQueryComputationReader<'a, 'b, 'c, BodySchema, ReportOp>;
type InputDenial = WorthQueryComputationInputDenial<WorthQueryOperationBodyDenial>;

fn related(reader: &mut Reader<'_, '_, '_>, root: &Identity) -> Result<Vec<Identity>, InputDenial> {
    let mut bodies = vec![root.clone()];
    bodies.extend(
        reader
            .derived_relations_from(RelatedBodies::reference(), root)?
            .iter()
            .map(|edge| edge.to().clone()),
    );
    Ok(bodies)
}

fn id(reader: &mut Reader<'_, '_, '_>, body: &Identity) -> Result<u64, InputDenial> {
    Ok(reader
        .field(body, BodyRow::COL.id)?
        .expect("every body has an id"))
}

pub struct ReportOwner;

impl WorthQueryPartitionedComputationOwner<BodySchema, Bodies, ReportComputation> for ReportOwner {
    type Operation = ReportOp;
    type Item = BodyKey;
    type Gathered = (u64, Vec<u64>);
    type PartitionResult = String;
    type Output = String;
    type Stopped = WorthQueryOperationBodyDenial;

    fn partitions(
        &self,
        reader: &mut Reader<'_, '_, '_>,
        root: &Identity,
    ) -> Result<WorthQueryComputationPartitionPlan<BodyKey>, InputDenial> {
        let mut keys = Vec::new();
        for body in related(reader, root)? {
            keys.push(BodyKey(id(reader, &body)?));
        }
        Ok(WorthQueryComputationPartitionPlan::keyed(keys, |key| {
            worth_execution::PartitionItemId(key.0)
        }))
    }

    fn partition_key(
        &self,
        _: &mut Reader<'_, '_, '_>,
        _: &Identity,
        key: &BodyKey,
    ) -> Result<BodyKey, InputDenial> {
        Ok(*key)
    }

    fn gather(
        &self,
        reader: &mut Reader<'_, '_, '_>,
        root: &Identity,
        partition: WorthQueryComputationPartitionMembers<'_, BodyKey, BodyKey>,
    ) -> Result<(u64, Vec<u64>), InputDenial> {
        for body in related(reader, root)? {
            if id(reader, &body)? != partition.key().0 {
                continue;
            }
            let size = reader
                .field(&body, BodyRow::COL.size)?
                .expect("every body has a size");
            let mut touched = Vec::new();
            for edge in reader.relations_from(Touches::reference(), &body)? {
                touched.push(id(reader, edge.to())?);
            }
            touched.sort_unstable();
            return Ok((size, touched));
        }
        unreachable!("a planned body stays related within its own decision")
    }

    fn compute_partition(
        &self,
        partition: WorthQueryComputationPartitionView<'_, BodyKey, (u64, Vec<u64>)>,
        checkpoint: &mut WorthQueryManagedComputationCheckpoint<'_>,
    ) -> Result<String, WorthQueryManagedComputationDenial<WorthQueryOperationBodyDenial>> {
        checkpoint.poll()?;
        let (size, touched) = partition.gathered();
        Ok(format!("{}:{size}{touched:?};", partition.key().0))
    }

    fn reducer(&self) -> WorthQueryDeterministicReducer<String> {
        WorthQueryDeterministicReducer::canonical(String::new, |left, right| {
            format!("{left}{right}")
        })
    }

    fn complete(&self, report: String) -> Result<String, WorthQueryOperationBodyDenial> {
        Ok(report)
    }
}

pub struct ReportHandler(
    WorthQueryInstalledPartitionedComputation<BodySchema, Bodies, ReportComputation, ReportOwner>,
);

pub(super) fn configure(
    setup: &mut WorthQueryApplicationContributionSetup<'_, BodySchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let report = setup.partitioned_computation::<Bodies, ReportComputation, _>(ReportOwner)?;
    setup.handler::<ReportBinding, _>(ReportHandler(report))
}

impl OperationHandler<BodySchema, ReportBinding> for ReportHandler {
    fn decide(
        &self,
        _: &ReportTouches,
        _: &mut DecisionReader<'_, '_, '_, BodySchema, ReportBinding>,
    ) -> Result<String, HandlerFailure<WorthQueryOperationBodyDenial>> {
        unreachable!("the report runs through its prepared decision")
    }

    fn prepare_decision(
        &self,
        input: &ReportTouches,
        reader: &mut DecisionReader<'_, '_, '_, BodySchema, ReportBinding>,
    ) -> WorthQueryDecisionPlan<String, WorthQueryOperationBodyDenial> {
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
                    Ok(report) => HandlerResult::Completed(report),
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
        _: &ReportTouches,
        report: String,
        _: &mut CandidateWriter<'_, BodySchema, ReportBinding>,
    ) -> Result<String, HandlerFailure<WorthQueryOperationBodyDenial>> {
        Ok(report)
    }
}
