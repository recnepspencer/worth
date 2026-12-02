//! A coupled producer whose input capture resolves held member names.
//!
//! A `touch` edit of model `key` writes another member's value and demands
//! the `anchored` output of that model. Both phases of the output's producer
//! capture their inputs first (`anchors`): the capture resolves the names a
//! court registered, with `resolve` or `resolve_in`, and reads each resolved
//! member's fields. The Initial creates and names output `anchored:<model>`
//! at 1 and each Preserve adds one, so the output's value counts the
//! decisions that ran.
//!
//! Only the anchored world (`world`) declares and installs any of this.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

pub mod anchors;
mod courts;
pub mod phases;
mod world;
pub use world::{installing, AnchoredWorld};

pub const PROFILE: &str = "anchored";

pub fn output_key(model: &str) -> String {
    format!("anchored:{model}")
}

pub struct Family;
impl WorthQueryProducerOutputFamily<Schema> for Family {
    type Source = query::model::Binding;
    type Entity = Member;
    const IDENTITY: &'static str = PROFILE;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Initial),
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Preserve),
    ];
    fn profile_kind(_: &query::Row) -> &'static str {
        PROFILE
    }
}
#[derive(Clone)]
pub struct Demand(pub String);
impl WorthQueryApplicationOutputDemand<Schema> for Demand {
    type OutputFamily = Family;
    fn source_intent(&self) -> query::model::Read {
        query::model::Read(self.0.clone())
    }
}

pub struct Feature;
pub struct InputPort;
pub struct PrerequisiteInput;
pub struct OutputPort;
impl ApplicationFeature<Schema> for Feature {
    type Inputs = ApplicationFeatureInputList<
        InputPort,
        ApplicationFeatureInputList<PrerequisiteInput, ApplicationFeatureInputLeaf>,
    >;
    const IDENTITY: &'static str = "persistent-naming.anchored.feature";
}
impl ApplicationInputPort<Schema, Feature> for InputPort {
    type Value = query::RowBinding;
    const IDENTITY: &'static str = "anchored-source";
    const REQUIRED: bool = false;
}
impl ApplicationInputPort<Schema, Feature> for PrerequisiteInput {
    type Value = query::RowBinding;
    const IDENTITY: &'static str = "anchored-prerequisite";
    const REQUIRED: bool = false;
}
impl ApplicationOutputPort<Schema, Feature> for OutputPort {
    type Value = query::RowBinding;
    const IDENTITY: &'static str = "anchored-result";
}
/// The model's anchored output, which its producer family derives.
pub struct Artifact;
pub struct OneModel;
impl ApplicationLocalityScope for OneModel {
    const IDENTITY: &'static str = "persistent-naming.anchored.one-model";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
impl ApplicationDerivedArtifact<Schema, Feature> for Artifact {
    type Output = OutputPort;
    type Locality = OneModel;
    const IDENTITY: &'static str = "persistent-naming.anchored.artifact";
    const RETENTION: ApplicationArtifactRetention = ApplicationArtifactRetention::Reconstructive;
    const SUCCESSION: ApplicationArtifactSuccession = ApplicationArtifactSuccession::Replace;
    const REQUIRED: bool = false;
    const PRODUCER_FAMILY: &'static str = PROFILE;
    const DEPENDENCIES: &'static [ApplicationArtifactDependency] =
        &[ApplicationArtifactDependency::new(
            <Binding as ApplicationMutationBinding<Schema>>::IDENTITY,
        )];
    const REUSE_RULE: &'static str = "exact-source";
    const STOPPED_OUTCOME: &'static str = "persistent-naming.anchored.refused";
}

pub fn feature() -> ApplicationFeatureSpec {
    ApplicationFeatureSpec::root::<Schema, Feature>()
        .derived_artifact::<Artifact>()
        .conditional_mutation::<phases::initial::Binding>()
        .conditional_mutation::<phases::preserve::Binding>()
        .finish()
}

/// Every touch of a model requires that model's anchored output.
pub struct Start;
impl ApplicationConnectionIdentity for Start {
    const IDENTITY: &'static str = "persistent-naming.anchored-start";
}
impl ApplicationOccurrenceConnectionBinding<Schema, Entry, Feature> for Start {}
pub type StartConnection =
    ApplicationConnectionRef<Schema, Entry, EntryOutput, Feature, InputPort, Start>;
impl WorthQueryApplicationRequiredOutputConnection<Schema> for Start {
    type Source = Binding;
    type Demand = Demand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        input: &Intent,
    ) -> Result<Demand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(Demand(input.model.clone()))
    }
}
impl WorthQueryApplicationRequiredOutputSource<Schema, Start> for Binding {
    fn demand_from_source(
        input: &Intent,
    ) -> Result<Demand, WorthQueryRequiredOutputConnectionDenial> {
        <Start as WorthQueryApplicationRequiredOutputConnection<Schema>>::demand_from_source(input)
    }
}

/// The parent port a capture must declare. No anchored output requires another.
pub struct NoPrerequisite;
impl ApplicationConnectionIdentity for NoPrerequisite {
    const IDENTITY: &'static str = "persistent-naming.anchored-no-prerequisite";
}
impl ApplicationOccurrenceConnectionBinding<Schema, Feature, Feature> for NoPrerequisite {}
impl WorthQueryApplicationDependentOutputConnection<Schema> for NoPrerequisite {
    type RootDemand = Demand;
    type Demand = Demand;
    type Discovery = query::model::Read;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn discovery_from_root(
        root: &Demand,
    ) -> Result<query::model::Read, WorthQueryRequiredOutputConnectionDenial> {
        Ok(query::model::Read(root.0.clone()))
    }
    fn demands_from_discovery(
        _: &query::Row,
    ) -> Result<Vec<Demand>, WorthQueryRequiredOutputConnectionDenial> {
        Ok(Vec::new())
    }
}
pub type Prerequisite = ApplicationConnectionRef<
    Schema,
    Feature,
    OutputPort,
    Feature,
    PrerequisiteInput,
    NoPrerequisite,
>;

pub struct Capture;
impl WorthQueryProducerInputCaptureDefinition<Schema> for Capture {
    type OutputFamily = Family;
    type Parents = (Prerequisite,);
    const IDENTITY: &'static str = "persistent-naming.anchored.capture.v1";
}
pub struct Anchoring;
impl ApplicationOccurrenceComponent<Schema> for Anchoring {
    type Connections = (ApplicationCapturedInputConnection<Prerequisite, Capture>,);
}
pub type Graph = ApplicationOutputGraph<StartConnection, ApplicationOutputOccurrences<Anchoring>>;
/// Every touch settles its model's anchored output before it commits.
pub struct Delivery;
impl ApplicationActionDelivery<Schema, Binding> for Delivery {
    type Mode = ApplicationFixedDeliveryMode<Graph, ApplicationNoProjection>;
    const IDENTITY: &'static str = "persistent-naming.anchored-delivery";
}
impl ApplicationFixedActionDelivery<Schema, Binding> for Delivery {
    type Root = Graph;
    type Projection = ApplicationNoProjection;
}

/// The authored edit: writes member `member`'s value, which no capture
/// reads, and demands model `model`'s anchored output.
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Intent {
    pub model: String,
    pub member: String,
    pub value: u64,
}
worth_query_structured_value_binding!(pub Input for Intent { identity: "persistent-naming.touch.v1" });
worth_query_operation!(pub Touch for Schema, input Input; access {
    read_fields: [ModelFactsRow::select_modelkey(), select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
    writes: [select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
});
fn scope(input: &Intent) -> String {
    input.model.clone()
}
worth_query_mutation_binding!(pub Binding for Intent, schema Schema,
    identity "persistent-naming.touch.v1", input Input, operation Touch, result edit::ResultBinding,
    idempotency String, identity "persistent-naming.touch-key.v1", decision WorthQueryInvariantMutationTarget<Schema, Member>, denial edit::DenialBinding,
    handler identity "persistent-naming.touch-handler.v1", program required,
    outputs NoApplicationMutationOutputs,
    principal Actor, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ModelKey, field ModelFactsRow::select_modelkey(), value scope,
);
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &Intent,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Member>, HandlerFailure<edit::Denial>>
    {
        let result = (|| {
            let member = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"),
                input.member.clone(),
            )?;
            reader.field(&member, value())?;
            reader.mutation_target(&member)
        })();
        result.map_err(HandlerFailure::Execution)
    }

    fn build_candidate(
        &self,
        input: &Intent,
        member: WorthQueryInvariantMutationTarget<Schema, Member>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
        writer
            .projected_entity(&member)
            .and_then(|member| writer.write_field(&member, value(), input.value))
            .map(|()| edit::Edited)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn value() -> MemberValue {
    select_field(Storage, Member, MemberFacts, "MemberValue")
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    if !installing() {
        return schema;
    }
    phases::declare(schema)
        .declared_operation::<Touch>(
            Touch::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<Binding>()
}

pub fn contracts(
    contracts: &mut WorthQueryApplicationContributionContracts<Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if !installing() {
        return Ok(());
    }
    contracts.producer::<phases::initial::Producer>()?;
    contracts.producer::<phases::preserve::Producer>()?;
    contracts.conditional::<phases::initial::Readiness>()?;
    contracts.conditional::<phases::preserve::Readiness>()?;
    Ok(())
}

pub fn install(
    setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    if !installing() {
        return Ok(());
    }
    setup.handler::<Binding, _>(Handler)?;
    use phases::{initial, preserve};
    setup.producer_with_input_capture::<initial::Producer, Capture, _>(
        initial::Provider,
        initial::Handler,
    )?;
    setup.producer_with_input_capture::<preserve::Producer, Capture, _>(
        preserve::Provider,
        preserve::Handler,
    )?;
    setup.conditional::<initial::Readiness>(())?;
    setup.conditional::<preserve::Readiness>(())
}

impl worth_query_decl::facade::application_schema::OperationWrites<Touch> for MemberValue {}
