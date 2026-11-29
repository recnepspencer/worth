use worth_query_host::facade::primary_graph::{
    WorthQueryEntityResolutionDenial, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryInvariantProjectionTraversalDenial,
};

#[derive(Debug)]
pub enum BankEstateLifecycleProjectionDenial {
    ReceiptIdentity(&'static str),
    RelationCardinality {
        relation: &'static str,
        expected: usize,
        observed: usize,
    },
    RelationTargetMismatch {
        relation: &'static str,
    },
    EntityResolution(Box<WorthQueryEntityResolutionDenial>),
    DecisionPlan(WorthQueryInvariantDecisionPlanDenial),
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
}

impl std::fmt::Display for BankEstateLifecycleProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReceiptIdentity(subject) => {
                write!(formatter, "invalid elevation receipt identity: {subject}")
            }
            Self::RelationCardinality {
                relation,
                expected,
                observed,
            } => write!(
                formatter,
                "lifecycle relation {relation} expected {expected} target, observed {observed}"
            ),
            Self::RelationTargetMismatch { relation } => {
                write!(
                    formatter,
                    "lifecycle relation {relation} targets the wrong estate"
                )
            }
            Self::EntityResolution(denial) => denial.fmt(formatter),
            Self::DecisionPlan(denial) => denial.fmt(formatter),
            Self::Traversal(denial) => denial.fmt(formatter),
        }
    }
}

impl From<WorthQueryEntityResolutionDenial> for BankEstateLifecycleProjectionDenial {
    fn from(denial: WorthQueryEntityResolutionDenial) -> Self {
        Self::EntityResolution(Box::new(denial))
    }
}

crate::bank_projection::projection_sources!(
    BankEstateLifecycleProjectionDenial,
    Conflict,
    worth_query_host::facade::Disposition::Retry(
        worth_query_host::facade::RetryHint::AfterBasisAdvance
    ); EntityResolution
);
