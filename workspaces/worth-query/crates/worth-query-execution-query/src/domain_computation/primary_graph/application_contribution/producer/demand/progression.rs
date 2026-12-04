use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_installation::facade::ApplicationSchema;

use super::super::WorthQueryProducerCommitAuthority;
use super::disclosure::validate_disclosure;
use super::own_effect_observation::{self, Stage};
use super::WorthQueryOutputDemandDenialKind;
pub use super::{
    FamilySourceQuery, FamilySourceValue, WorthQueryAdmittedOutputDemand,
    WorthQueryOutputDemandAdvance, WorthQueryOutputDemandDenial, WorthQueryProducerOutputFamily,
};

pub use required_wave::performed::{DecisionInput, PerformedMembers, SelectedDecisionInput};
pub use required_wave::{
    CurrentBasis, CurrentProof, MatchedRequiredPredecessors, ReboundConsumedOutput,
    ResolvedRequiredPredecessors,
};
pub mod admission;
mod caller_pass;
use caller_pass::CallerPass;
mod durable_output;
mod recorded_prerequisites;
mod refresh;
mod rejoin;
mod required_fresh;
pub mod required_wave;
pub mod retained_read;
mod selected_program;
mod source_recovery;
mod unavailable;
mod validated;

pub fn denial(
    kind: WorthQueryOutputDemandDenialKind,
    subject: impl Into<std::borrow::Cow<'static, str>>,
) -> WorthQueryOutputDemandDenial {
    WorthQueryOutputDemandDenial::new(kind, subject)
}

mod caller_pass_observation;

mod court_doors_for_test;

mod coordination;
