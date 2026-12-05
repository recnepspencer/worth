use worth_query_admission::facade::{
    application_query::WorthQueryAdmittedApplicationQueryParameters,
    graph_obligation::{WorthQueryAdmittedGraphWorkPlan, WorthQueryGraphWorkIntent},
};
use worth_query_admission::integration::{
    admit_application_query_graph_work, derive_graph_read_access_requirements_for_contract,
    review_application_query_graph_work, select_installed_graph_obligations,
    WorthQueryReviewedApplicationQueryGraphWork,
};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;

use worth_query_installation::facade::{
    WorthQueryCanonicalWorkPhases, WorthQueryInstalledApplicationQuery,
    WorthQueryInstalledGraphObligationSetIdentity,
};
use worth_relational::facade::indexes::DerivedIndexId;

mod admitted_graph;
mod continuation_index;
mod ordinary;
mod prepared_permission;
mod readmitted;
use continuation_index::continuation_index_id;

use super::denial::{denial, graph_work_denial};
use crate::domain_computation::primary_graph::application_query::admission_preparation::validate_admission_request;
use crate::domain_computation::primary_graph::application_query::basis::WorthQueryApplicationQueryBasisCustody;
use crate::domain_computation::primary_graph::application_query::disclosure::FundedDisclosureContract;
use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryAdmittedApplicationDisclosureContract;
use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryPendingApplicationQueryGovernance;
use crate::domain_computation::primary_graph::application_query::graph_read_plan_binding::WorthQueryQueryIndexPosture;
use crate::domain_computation::primary_graph::application_query::runtime_support::primary_graph_support_inventory;
use crate::domain_computation::primary_graph::application_query::WorthQueryAdmittedApplicationQueryPlan;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAccessContext;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAdmissionDenial;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAdmissionDenialKind;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryControls;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraph;
use crate::domain_computation::provider_session::{
    WorthQueryGraphWorkAccessContextAffinity, WorthQueryManagedGraphWorkSession,
};

struct PreparedApplicationQueryGraphWork {
    plan: WorthQueryAdmittedGraphWorkPlan,
    obligation_identity: WorthQueryInstalledGraphObligationSetIdentity,
    disclosure: FundedDisclosureContract,
    canonical_work: WorthQueryCanonicalWorkPhases,
    continuation_index_id: Option<DerivedIndexId>,
}

struct ReviewedApplicationQueryGraphWork {
    work: WorthQueryReviewedApplicationQueryGraphWork,
    obligation_identity: WorthQueryInstalledGraphObligationSetIdentity,
}

mod coordination;
