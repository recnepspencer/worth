//! The producer pair behind the outline, and the capture both publish from.
use worth_query_decl::facade::application_program::*;
use worth_query_host::facade::application_contribution::*;

use super::operation::*;
use super::program::Prerequisite;
use super::schema::*;

pub const PROFILE: &str = "sketch-outline";
const FIRST: &str = "producer-fragment.dx.first-outline.v1";
const LATER: &str = "producer-fragment.dx.later-outline.v1";

pub struct OutlineFamily;
impl WorthQueryProducerOutputFamily<SketchSchema> for OutlineFamily {
    type Source = ReadSketchBinding;
    type Entity = Outline;
    const IDENTITY: &'static str = PROFILE;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Initial),
        WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Preserve),
    ];
    fn profile_kind(_: &SketchView) -> &'static str {
        PROFILE
    }
}

/// Asks for the outline of one sketch.
#[derive(Clone)]
pub struct OutlineDemand(pub u64);
impl WorthQueryApplicationOutputDemand<SketchSchema> for OutlineDemand {
    type OutputFamily = OutlineFamily;
    fn source_intent(&self) -> ReadSketch {
        ReadSketch { sketch: self.0 }
    }
}

pub struct Capture;
impl WorthQueryProducerInputCaptureDefinition<SketchSchema> for Capture {
    type OutputFamily = OutlineFamily;
    type Parents = (Prerequisite,);
    const IDENTITY: &'static str = "producer-fragment.dx.capture.v1";
}

/// The sketch's elements as the capture described them.
#[derive(worth_foundational::facade::ChargedBytes)]
#[charged_bytes(crate = "worth_foundational::facade")]
pub struct Captured {
    pub elements: String,
}

#[derive(Clone, Default)]
pub struct Outliner {
    pub read_elements_in_decision: bool,
    pub link_effect: Option<super::outline_link::LinkEffect>,
}

pub struct FirstProducer;
pub struct LaterProducer;

macro_rules! producer {
    ($producer:ident($identity:ident, $posture:ident): $binding:ident($input:ident) => $role:ident) => {
        impl WorthQueryApplicationProducerBinding<SketchSchema> for $producer {
            type Operation = $binding;
            type OutputFamily = OutlineFamily;
            type Provider = Outliner;
            type OutputRole = $role;
            const IDENTITY: &'static str = $identity;
            const APPLICABILITY: &'static [WorthQueryProducerApplicability] =
                &[WorthQueryProducerApplicability::new(
                    PROFILE,
                    WorthQueryProducerLifecyclePosture::$posture,
                )];
            const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
            const OWNERSHIP: ProducerPublicationOwnership =
                ProducerPublicationOwnership::SourceScopeCascade;
            const PREDECESSOR_READS: Option<
                WorthQueryProducerObservationReadContract<SketchSchema>,
            > = Some(WorthQueryProducerObservationReadContract::new(&[
                WorthQueryProducerObservationReadOperation::new(ReadElements::reference()),
                WorthQueryProducerObservationReadOperation::new(ReadElementRows::reference()),
            ]));
            const REUSE_POLICY: &'static str = "exact-source";
            const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
                Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
                    WorthQueryDecisionContextDependencies::SCOPE,
                ));
            fn input_capture() -> Option<WorthQueryProducerInputCaptureContract<SketchSchema>> {
                Some(WorthQueryProducerInputCaptureContract::new::<Capture>())
            }
        }
        impl WorthQueryApplicationProducerProvider<SketchSchema, $producer> for Outliner {
            type DenialValue = WorthQueryUndeclaredProducerDenial;
            const SEMANTIC_IDENTITY: &'static str = $identity;
            fn operation_input(&self, sketch: &SketchView) -> $input {
                $input { sketch: sketch.id }
            }
            fn idempotency_key(&self, _: &SketchView, identity: &[u8; 32]) -> u64 {
                let (key, _) = identity.split_first_chunk().expect("32 bytes");
                u64::from_le_bytes(*key)
            }
        }
    };
}
producer!(FirstProducer(FIRST, Initial): FirstOutlineBinding(FirstOutline) => CreatedOutline);
producer!(LaterProducer(LATER, Preserve): LaterOutlineBinding(LaterOutline) => KeptOutline);
