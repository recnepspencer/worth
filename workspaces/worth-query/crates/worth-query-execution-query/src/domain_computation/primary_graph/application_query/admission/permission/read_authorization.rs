//! Observe READ on the genuine issued source root, independently of payload policy.
use super::*;

type ReadAuthorization = (
    WorthQueryRetainedAuthorizationDecisionFacts,
    WorthQueryApplicationAuthorizationWorkEvidence,
);

mod coordination;
