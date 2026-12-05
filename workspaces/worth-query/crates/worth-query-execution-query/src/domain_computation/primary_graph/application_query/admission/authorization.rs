use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;

use crate::domain_computation::primary_graph::application_query::disclosure::WorthQueryApplicationQueryGovernance;

use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationAuthorizationWorkEvidence;

pub struct AdmittedApplicationQueryAuthorities {
    pub authorization: WorthQueryRetainedAuthorizationDecisionFacts,
    pub authorization_work: WorthQueryApplicationAuthorizationWorkEvidence,
    pub governance: WorthQueryApplicationQueryGovernance,
    pub exact_access_snapshot: Option<worth_relational::facade::snapshots::SnapshotId>,
}

mod coordination;
