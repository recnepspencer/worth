//! Two coupled producers cut one sheet per panel: the first creates it, and
//! each later cut revises that same sheet.
use worth_query_decl::facade::{application_schema::*, WorthQueryProducer};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

use super::cut::*;
use super::schema::*;

const PROFILE: &str = "panel-sheet";
const INITIAL: &str = "diamond-readiness.first-cut.v1";
const PRESERVE: &str = "diamond-readiness.recut.v1";

pub struct SheetFamily;
impl WorthQueryProducerOutputFamily<PanelSchema> for SheetFamily {
    type Source = ReadPanelBinding;
    type Entity = Sheet;
    const IDENTITY: &'static str = PROFILE;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Initial),
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Preserve),
    ];
    fn profile_kind(_: &PanelView) -> &'static str {
        PROFILE
    }
}

/// Asks for the sheet cut from one panel.
#[derive(Clone)]
pub struct SheetDemand(pub u64);
impl WorthQueryApplicationOutputDemand<PanelSchema> for SheetDemand {
    type OutputFamily = SheetFamily;
    fn source_intent(&self) -> ReadPanel {
        ReadPanel { panel: self.0 }
    }
}

#[derive(WorthQueryProducer)]
#[worth_query(
    schema = PanelSchema, identity = INITIAL, operation = FirstCutBinding, family = SheetFamily,
    provider = Cutter, role = CreatedSheet, reuse = "exact-source",
    applicability = &[WorthQueryProducerApplicability::new(
        PROFILE, WorthQueryProducerLifecyclePosture::Initial,
    )],
    ownership = ProducerPublicationOwnership::SourceScopeCascade,
    predecessor_reads = WorthQueryProducerObservationReadContract::new(&[]),
)]
pub struct FirstCutProducer;

/// Also declares that an unchanged input keeps the sheet it was cut from.
pub struct RecutProducer;
impl WorthQueryApplicationProducerBinding<PanelSchema> for RecutProducer {
    type Operation = RecutBinding;
    type OutputFamily = SheetFamily;
    type Provider = Cutter;
    type OutputRole = KeptSheet;
    const IDENTITY: &'static str = PRESERVE;
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] =
        &[WorthQueryProducerApplicability::new(
            PROFILE,
            WorthQueryProducerLifecyclePosture::Preserve,
        )];
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
    const OWNERSHIP: ProducerPublicationOwnership =
        ProducerPublicationOwnership::SourceScopeCascade;
    const PREDECESSOR_READS: Option<WorthQueryProducerObservationReadContract<PanelSchema>> =
        Some(WorthQueryProducerObservationReadContract::new(&[]));
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
        Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
            WorthQueryDecisionContextDependencies::NONE,
        ));
}

fn publication_key(identity: &[u8; 32]) -> u64 {
    let (key, _) = identity.split_first_chunk().expect("32 bytes");
    u64::from_le_bytes(*key)
}

impl WorthQueryApplicationProducerProvider<PanelSchema, FirstCutProducer> for Cutter {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = INITIAL;
    fn operation_input(&self, panel: &PanelView) -> FirstCut {
        FirstCut {
            panel: panel.id,
            width: panel.width,
        }
    }
    fn idempotency_key(&self, _: &PanelView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}

impl WorthQueryApplicationProducerProvider<PanelSchema, RecutProducer> for Cutter {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = PRESERVE;
    fn operation_input(&self, panel: &PanelView) -> Recut {
        Recut {
            panel: panel.id,
            width: panel.width,
        }
    }
    fn idempotency_key(&self, _: &PanelView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}
