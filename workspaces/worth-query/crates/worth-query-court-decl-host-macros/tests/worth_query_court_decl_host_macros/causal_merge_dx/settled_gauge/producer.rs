//! Deterministic calibration from one part's width.
use super::super::measure::{publication_key, Target, RELATIONAL};
use super::super::{execution, Failure};
use super::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_operation::*, WorthQueryAction};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

#[derive(Clone)]
pub struct GaugeDemand(pub u64);
impl WorthQueryApplicationOutputDemand<PartSchema> for GaugeDemand {
    type OutputFamily = GaugeFamily;
    fn source_intent(&self) -> ReadPart {
        ReadPart { part: self.0 }
    }
}
pub struct GaugeFamily;
impl WorthQueryProducerOutputFamily<PartSchema> for GaugeFamily {
    type Source = ReadPartBinding;
    type Entity = Gauge;
    const IDENTITY: &'static str = "causal-merge.dx.gauge";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[INITIAL, PRESERVE];

    fn profile_kind(_: &PartView) -> &'static str {
        Self::IDENTITY
    }
}
const INITIAL: WorthQueryProducerApplicability = WorthQueryProducerApplicability::new(
    GaugeFamily::IDENTITY,
    WorthQueryProducerLifecyclePosture::Initial,
);
const PRESERVE: WorthQueryProducerApplicability = WorthQueryProducerApplicability::new(
    GaugeFamily::IDENTITY,
    WorthQueryProducerLifecyclePosture::Preserve,
);
const EXACT: Option<WorthQueryProducerInputReuseContract> =
    Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
        WorthQueryDecisionContextDependencies::NONE,
    ));
const CREATE: &str = "causal-merge.dx.create-gauge";
const UPDATE: &str = "causal-merge.dx.update-gauge";

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member, principal_only,
    input = CreateGaugeInput, operation = CreateGaugeOp, binding = CreateGaugeBinding,
    result = UnitApplicationValueBinding, decision = Target<Part>,
    outputs = GaugeCreation, require_from_query = ReadPartQuery,
    access(read_entities: [Part]; read_fields: [PartRow::COL.id];
           creates: [Gauge]; links: [GaugePart]; writes_records: [GaugeFacts];)
)]
pub struct CreateGauge {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub adjustment: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member, principal_only,
    input = UpdateGaugeInput, operation = UpdateGaugeOp, binding = UpdateGaugeBinding,
    result = UnitApplicationValueBinding, decision = Target<Gauge>,
    outputs = GaugeUpdate, require_from_query = ReadPartQuery,
    access(read_entities: [Gauge]; read_fields: [GaugeRow::COL.adjustment];
           writes: [GaugeRow::COL.adjustment];)
)]
pub struct UpdateGauge {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub adjustment: u64,
}

pub struct GaugeCreation;
pub struct CreatedGauge;
impl WorthQueryApplicationOutputRole for CreatedGauge {
    type Schema = PartSchema;
    type Contract = GaugeCreation;
    type Entity = Gauge;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "gauge";
}
impl ApplicationMutationOutputContract<PartSchema> for GaugeCreation {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<CreatedGauge as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

pub struct GaugeUpdate;
pub struct KeptGauge;
impl WorthQueryApplicationOutputRole for KeptGauge {
    type Schema = PartSchema;
    type Contract = GaugeUpdate;
    type Entity = Gauge;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "gauge";
}
impl ApplicationMutationOutputContract<PartSchema> for GaugeUpdate {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<KeptGauge as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

pub struct FirstGauge;
impl WorthQueryApplicationProducerBinding<PartSchema> for FirstGauge {
    type Operation = CreateGaugeBinding;
    type OutputFamily = GaugeFamily;
    type Provider = Calibrate;
    type OutputRole = CreatedGauge;
    const IDENTITY: &'static str = CREATE;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = &[INITIAL];
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
    const OWNERSHIP: ProducerPublicationOwnership =
        ProducerPublicationOwnership::SourceScopeCascade;
    const FRESH_EVALUATION: bool = true;
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> = EXACT;
}
pub struct RefreshGauge<const FRESHNESS: u8>;
impl<const FRESHNESS: u8> WorthQueryApplicationProducerBinding<PartSchema>
    for RefreshGauge<FRESHNESS>
{
    type Operation = UpdateGaugeBinding;
    type OutputFamily = GaugeFamily;
    type Provider = Calibrate;
    type OutputRole = KeptGauge;
    const IDENTITY: &'static str = UPDATE;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = &[PRESERVE];
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
    const OWNERSHIP: ProducerPublicationOwnership =
        ProducerPublicationOwnership::SourceScopeCascade;
    const FRESH_EVALUATION: bool = FRESHNESS == CANONICAL;
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> = EXACT;
}
pub type GaugePair<const FRESHNESS: u8> = WorthQueryRequiredFeaturePair<
    PartSchema,
    GaugeFeature,
    FirstGauge,
    WorthQueryProducerReadiness<GaugeFeature, FirstGauge>,
    RefreshGauge<FRESHNESS>,
    WorthQueryProducerReadiness<GaugeFeature, RefreshGauge<FRESHNESS>>,
>;

#[derive(Clone, Copy)]
pub struct Calibrate;
impl WorthQueryApplicationProducerProvider<PartSchema, FirstGauge> for Calibrate {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = CREATE;
    fn operation_input(&self, part: &PartView) -> CreateGauge {
        CreateGauge {
            part: part.id,
            adjustment: part.width.saturating_sub(2),
        }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}
impl<const FRESHNESS: u8> WorthQueryApplicationProducerProvider<PartSchema, RefreshGauge<FRESHNESS>>
    for Calibrate
{
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = UPDATE;
    fn operation_input(&self, part: &PartView) -> UpdateGauge {
        UpdateGauge {
            part: part.id,
            adjustment: part.width.saturating_sub(2),
        }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}

impl OperationHandler<PartSchema, CreateGaugeBinding> for Calibrate {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        input: &CreateGauge,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, CreateGaugeBinding>,
    ) -> Result<Target<Part>, Failure> {
        let part = reader
            .resolve_entity(PartRow::COL.id, input.part)
            .map_err(execution)?;
        reader.mutation_target(&part).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &CreateGauge,
        part: Target<Part>,
        writer: &mut CandidateWriter<'_, PartSchema, CreateGaugeBinding>,
    ) -> Result<(), Failure> {
        let part = writer.projected_entity(&part).map_err(execution)?;
        let key = WorthQueryApplicationEntityKey::new(format!("gauge-{}", input.part))
            .map_err(execution)?;
        let gauge = writer
            .create_entity_in_context(&part, Gauge::reference(), key)
            .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(
            &gauge.for_fragment(),
            GaugeFacts,
            &GaugeRow {
                part: input.part,
                adjustment: input.adjustment,
            },
            &mut |_, _| Ok(()),
        )
        .map_err(execution)?;
        view.link(&gauge.for_fragment(), GaugePart, &part.for_fragment())
            .map_err(execution)?;
        writer
            .create_output::<CreatedGauge>(&gauge)
            .map_err(execution)
    }
}
impl OperationHandler<PartSchema, UpdateGaugeBinding> for Calibrate {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        _: &UpdateGauge,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, UpdateGaugeBinding>,
    ) -> Result<Target<Gauge>, Failure> {
        let gauge = reader.prior_output_preserved_or_created::<UpdateGaugeBinding, KeptGauge, CreateGaugeBinding, CreatedGauge>().map_err(execution)?;
        reader.write_target(&gauge).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &UpdateGauge,
        gauge: Target<Gauge>,
        writer: &mut CandidateWriter<'_, PartSchema, UpdateGaugeBinding>,
    ) -> Result<(), Failure> {
        let gauge = writer.projected_entity(&gauge).map_err(execution)?;
        writer
            .write_field(&gauge, GaugeRow::COL.adjustment, input.adjustment)
            .map_err(execution)?;
        writer
            .preserve_output::<KeptGauge>(&gauge)
            .map_err(execution)
    }
}
