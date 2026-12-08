//! A footprint is measured from its part alone: the first measure creates it,
//! and each later one writes its whole area again.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::*, *},
    worth_query_operation, WorthQueryAction, WorthQueryProducer,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

use super::fresh_measure::{FreshRemeasureBinding, FreshlyKeptFootprint};
use super::schema::*;
use super::{execution, Failure};

pub type Target<E> = WorthQueryInvariantMutationTarget<PartSchema, E>;

const PROFILE: &str = "part-footprint";
const INITIAL: &str = "causal-merge.dx.first-measure.v1";
const PRESERVE: &str = "causal-merge.dx.remeasure.v1";

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = FirstMeasureInput, operation = FirstMeasureOp, binding = FirstMeasureBinding,
    result = UnitApplicationValueBinding, decision = Target<Part>,
    outputs = FirstMeasureOutputs, require_from_query = ReadPartQuery,
    access(
        read_entities: [Part];
        read_fields: [PartRow::COL.id, PartRow::COL.material];
        creates: [Footprint];
        links: [PartFootprint];
        writes_records: [FootprintFacts];
        reads_one_of: [MeasureOutcomeCases];
        writes_one_of: [MeasureOutcomeCases];
    )
)]
pub struct FirstMeasure {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub area: u64,
}
impl ApplicationOperationAuthorization<PartSchema> for FirstMeasureOp {
    type Mode = PrincipalOnly;
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = RemeasureInput, operation = RemeasureOp, binding = RemeasureBinding,
    result = UnitApplicationValueBinding, decision = Target<Footprint>,
    outputs = RemeasureOutputs, require_from_query = ReadPartQuery,
    access(
        read_entities: [Part, Footprint];
        read_fields: [PartRow::COL.id, PartRow::COL.width, PartRow::COL.depth, FootprintRow::COL.area];
        read_relations: [PartFootprint];
        writes: [FootprintRow::COL.area];
        reads_one_of: [MeasureOutcomeCases];
        writes_one_of: [MeasureOutcomeCases];
    )
)]
pub struct Remeasure {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub area: u64,
}
impl ApplicationOperationAuthorization<PartSchema> for RemeasureOp {
    type Mode = PrincipalOnly;
}

pub struct FirstMeasureOutputs;
pub struct CreatedFootprint;
impl WorthQueryApplicationOutputRole for CreatedFootprint {
    type Schema = PartSchema;
    type Contract = FirstMeasureOutputs;
    type Entity = Footprint;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "footprint";
}
impl ApplicationMutationOutputContract<PartSchema> for FirstMeasureOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<CreatedFootprint as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

pub struct RemeasureOutputs;
pub struct KeptFootprint;
impl WorthQueryApplicationOutputRole for KeptFootprint {
    type Schema = PartSchema;
    type Contract = RemeasureOutputs;
    type Entity = Footprint;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "footprint";
}
impl ApplicationMutationOutputContract<PartSchema> for RemeasureOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<KeptFootprint as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

pub struct FootprintFamily;
impl WorthQueryProducerOutputFamily<PartSchema> for FootprintFamily {
    type Source = ReadPartBinding;
    type Entity = Footprint;
    const IDENTITY: &'static str = PROFILE;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Initial),
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Preserve),
    ];
    fn profile_kind(_: &PartView) -> &'static str {
        PROFILE
    }
}

/// Asks for the footprint of one part.
#[derive(Clone)]
pub struct FootprintDemand(pub u64);
impl WorthQueryApplicationOutputDemand<PartSchema> for FootprintDemand {
    type OutputFamily = FootprintFamily;
    fn source_intent(&self) -> ReadPart {
        ReadPart { part: self.0 }
    }
}

pub struct FirstMeasureProducer;

impl WorthQueryApplicationProducerBinding<PartSchema> for FirstMeasureProducer {
    type Operation = FirstMeasureBinding;
    type OutputFamily = FootprintFamily;
    type Provider = Measurer;
    type OutputRole = CreatedFootprint;
    const IDENTITY: &'static str = INITIAL;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] =
        &[WorthQueryProducerApplicability::new(
            PROFILE,
            WorthQueryProducerLifecyclePosture::Initial,
        )];
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
    const OWNERSHIP: ProducerPublicationOwnership =
        ProducerPublicationOwnership::SourceScopeCascade;
    const FRESH_EVALUATION: bool = true;
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
        Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
            WorthQueryDecisionContextDependencies::NONE,
        ));
}

#[derive(WorthQueryProducer)]
#[worth_query(
    schema = PartSchema, identity = PRESERVE, operation = RemeasureBinding,
    family = FootprintFamily, provider = Measurer, role = KeptFootprint, reuse = "exact-source",
    applicability = &[WorthQueryProducerApplicability::new(
        PROFILE, WorthQueryProducerLifecyclePosture::Preserve,
    )],
    ownership = ProducerPublicationOwnership::SourceScopeCascade,
    predecessor_reads = WorthQueryProducerObservationReadContract::new(&[
        WorthQueryProducerObservationReadOperation::new(ReadOldPart::reference()),
    ]),
)]
pub struct RemeasureProducer;

worth_query_operation!(pub ReadOldPart for PartSchema, input RemeasureInput; access {
    read_entities: [Part];
    read_fields: [PartRow::COL.id, PartRow::COL.width];
    principal_only: [];
});
impl ApplicationOperationAuthorization<PartSchema> for ReadOldPart {
    type Mode = PrincipalOnly;
}

pub(super) fn publication_key(identity: &[u8; 32]) -> u64 {
    let (key, _) = identity.split_first_chunk().expect("32 bytes");
    u64::from_le_bytes(*key)
}

#[derive(Clone)]
pub struct Measurer {
    pub material_probes: usize,
    pub publish_outcome: bool,
    pub trace: Option<std::sync::Arc<std::sync::Mutex<Vec<MeasureEvent>>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MeasureEvent {
    Initial(u64),
    Preserved(u64),
    PreviousWidth(u64),
    Fresh(u64),
}

impl Measurer {
    pub fn record(&self, event: MeasureEvent) {
        if let Some(trace) = &self.trace {
            trace.lock().unwrap().push(event);
        }
    }
}

pub(super) const MATERIAL_PROBE_BYTES: usize = 57 * 1024;

impl WorthQueryApplicationProducerProvider<PartSchema, FirstMeasureProducer> for Measurer {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = INITIAL;
    fn operation_input(&self, part: &PartView) -> FirstMeasure {
        let area = part.area();
        FirstMeasure {
            part: part.id,
            area,
        }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}

impl WorthQueryApplicationProducerProvider<PartSchema, RemeasureProducer> for Measurer {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = PRESERVE;
    fn operation_input(&self, part: &PartView) -> Remeasure {
        let area = part.area();
        Remeasure {
            part: part.id,
            area,
        }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}

thread_local! {
    /// While set, every measure is refused, as one a crash cut short would be.
    static REFUSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Does `act` while every measure is refused.
pub fn refusing_to_measure<T>(act: impl FnOnce() -> T) -> T {
    REFUSING.set(true);
    let done = act();
    REFUSING.set(false);
    done
}

pub(super) fn measuring() -> Result<(), Failure> {
    match REFUSING.get() {
        true => Err(execution(std::io::Error::other("measuring was cut short"))),
        false => Ok(()),
    }
}

pub(super) const RELATIONAL: Option<&[WorthQueryOperationDurableCapability]> =
    Some(&[WorthQueryOperationDurableCapability::RelationalMutation]);

impl OperationHandler<PartSchema, FirstMeasureBinding> for Measurer {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        input: &FirstMeasure,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, FirstMeasureBinding>,
    ) -> Result<Target<Part>, Failure> {
        measuring()?;
        self.record(MeasureEvent::Initial(input.part));
        let part = reader
            .resolve_entity(PartRow::COL.id, input.part)
            .map_err(execution)?;
        for alternative in 0..self.material_probes {
            let mut material = "m".repeat(MATERIAL_PROBE_BYTES);
            material.push_str(&alternative.to_string());
            let selected = reader
                .resolve_optional_entity(PartRow::COL.material, material)
                .map_err(execution)?;
            assert!(selected.is_none(), "the alternative material is absent");
        }
        reader.mutation_target(&part).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &FirstMeasure,
        part: Target<Part>,
        writer: &mut CandidateWriter<'_, PartSchema, FirstMeasureBinding>,
    ) -> Result<(), Failure> {
        let part = writer.projected_entity(&part).map_err(execution)?;
        let key = WorthQueryApplicationEntityKey::new(format!("footprint-{}", input.part))
            .map_err(execution)?;
        let footprint = writer
            .create_entity_in_context(&part, Footprint::reference(), key)
            .map_err(execution)?;
        let row = FootprintRow {
            part: input.part,
            area: input.area,
            label: format!("footprint-{}", input.part),
        };
        let (carrier, created) = (part.for_fragment(), footprint.for_fragment());
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(&created, FootprintFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)?;
        if self.publish_outcome {
            view.write_one_of(
                &created,
                &super::published_outcome_court::outcome(input.area),
                &mut |_, _| Ok(()),
            )
            .map_err(execution)?;
        }
        view.link(&carrier, PartFootprint, &created)
            .map_err(execution)?;
        writer
            .create_output::<CreatedFootprint>(&footprint)
            .map_err(execution)
    }
}

pub(super) fn footprint_target<B: ApplicationMutationBinding<PartSchema>>(
    reader: &mut DecisionReader<'_, '_, '_, PartSchema, B>,
) -> Result<WorthQueryInvariantEntityIdentity<PartSchema, Footprint>, Failure>
where
    Footprint: OperationReads<B::Operation>,
{
    if let Some(output) = reader
        .prior_output_if_present::<RemeasureBinding, KeptFootprint>()
        .map_err(execution)?
    {
        return Ok(output);
    }
    reader.prior_output_preserved_or_created::<
        FreshRemeasureBinding, FreshlyKeptFootprint, FirstMeasureBinding, CreatedFootprint,
    >().map_err(execution)
}

impl OperationHandler<PartSchema, RemeasureBinding> for Measurer {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        input: &Remeasure,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, RemeasureBinding>,
    ) -> Result<Target<Footprint>, Failure> {
        measuring()?;
        self.record(MeasureEvent::Preserved(input.part));
        super::spatial_settlement_court::incremental::probe(input.part, reader)?;
        if self.trace.is_some() {
            let part = reader
                .resolve_entity(PartRow::COL.id, input.part)
                .map_err(execution)?;
            match reader.predecessor_observation(ReadOldPart::reference(), |old| {
                let part = old.entity(Part::reference(), &part).map_err(execution)?;
                old.field(&part, PartRow::COL.width)
                    .map_err(execution)
                    .map(|width| width.expect("every part has a width"))
            }) {
                Ok(width) => self.record(MeasureEvent::PreviousWidth(width?)),
                Err(WorthQueryProducerObservationReadDenial::PredecessorBasisUnavailable) => {}
                Err(denial) => return Err(execution(denial)),
            }
        }
        let footprint = footprint_target(reader)?;
        // Ordinary measurement reconciles this output's existing link.
        assert_eq!(
            reader
                .relations_to(PartFootprint::reference(), &footprint)
                .map_err(execution)?
                .len(),
            1
        );
        // Observes the area it writes again, without reading it.
        reader.write_target(&footprint).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &Remeasure,
        footprint: Target<Footprint>,
        writer: &mut CandidateWriter<'_, PartSchema, RemeasureBinding>,
    ) -> Result<(), Failure> {
        let footprint = writer.projected_entity(&footprint).map_err(execution)?;
        let edit = FootprintArea {
            area: FieldEdit::Set(input.area),
        }
        .into_edit()
        .map_err(execution)?;
        let kept = footprint.for_fragment();
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.apply_edit(&kept, FootprintFacts, edit)
            .map_err(execution)?;
        if self.publish_outcome {
            view.write_one_of(
                &kept,
                &super::published_outcome_court::outcome(input.area),
                &mut |_, _| Ok(()),
            )
            .map_err(execution)?;
        }
        writer
            .preserve_output::<KeptFootprint>(&footprint)
            .map_err(execution)
    }
}
