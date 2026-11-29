//! Bank-owned projection denial taxonomy and Query crossing.

use bank_domain::proposals::BankProposalDenial;
use worth_query_host::facade::primary_graph::{
    WorthQueryEntityResolutionDenial, WorthQueryInvariantDecisionPlanDenial,
    WorthQueryInvariantProjectionTraversalDenial,
};

pub use worth_query_host::facade::primary_graph::WorthQueryInvariantAggregateDenial;

// Bank projections can add business refusals. Their native decision and walk
// failures always carry the original typed cause.
macro_rules! projection_sources {
    ($denial:ty, $class:ident, $disposition:expr $(, $variant:ident)* $(; $boxed:ident)?) => {
        impl From<worth_query_host::facade::primary_graph::WorthQueryInvariantProjectionTraversalDenial> for $denial {
            fn from(cause: worth_query_host::facade::primary_graph::WorthQueryInvariantProjectionTraversalDenial) -> Self {
                Self::Traversal(cause)
            }
        }

        impl From<worth_query_host::facade::primary_graph::WorthQueryInvariantDecisionPlanDenial> for $denial {
            fn from(cause: worth_query_host::facade::primary_graph::WorthQueryInvariantDecisionPlanDenial) -> Self {
                Self::DecisionPlan(cause)
            }
        }

        impl $denial {
            fn query_cause(&self) -> Option<&dyn worth_query_host::facade::Reportable> {
                match self {
                    Self::Traversal(cause) => Some(cause),
                    Self::DecisionPlan(cause) => Some(cause),
                    $(Self::$boxed(cause) => Some(cause.as_ref()),)?
                    $(Self::$variant(cause) => Some(cause),)*
                    _ => None,
                }
            }
        }

        impl std::error::Error for $denial {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                self.query_cause().map(|cause| cause as &dyn std::error::Error)
            }
        }

        impl worth_query_host::facade::Reportable for $denial {
            fn denial_class(&self) -> worth_query_host::facade::DenialClass {
                self.query_cause().map_or(worth_query_host::facade::DenialClass::$class, |cause| cause.denial_class())
            }

            fn disposition(&self) -> worth_query_host::facade::Disposition {
                self.query_cause().map_or($disposition, |cause| cause.disposition())
            }

            fn report_code(&self) -> worth_query_host::facade::ReportCode {
                worth_query_host::facade::ReportCode::new("bank.projection.refused").expect("static Bank report code")
            }

            fn diagnostic_summary(&self) -> &'static str {
                "The Bank projection was refused."
            }
        }
    };
}

pub(crate) use projection_sources;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BankProjectionDenial {
    InvalidSnapshotVersion,
    MissingField(&'static str),
    MissingRelation(&'static str),
    AmbiguousRelation(&'static str),
    EntityResolution(Box<WorthQueryEntityResolutionDenial>),
    Traversal(WorthQueryInvariantProjectionTraversalDenial),
    Aggregate(WorthQueryInvariantAggregateDenial),
    DecisionPlan(WorthQueryInvariantDecisionPlanDenial),
    AccountingRevisionMismatch,
    InvalidDomainState(BankProposalDenial),
}

pub(crate) fn missing_field<T>(
    value: Option<T>,
    field: &'static str,
) -> Result<T, BankProjectionDenial> {
    value.ok_or(BankProjectionDenial::MissingField(field))
}

impl std::fmt::Display for BankProjectionDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Bank invariant projection was refused.")
    }
}

impl From<WorthQueryEntityResolutionDenial> for BankProjectionDenial {
    fn from(denial: WorthQueryEntityResolutionDenial) -> Self {
        Self::EntityResolution(Box::new(denial))
    }
}

crate::bank_projection::projection_sources!(
    BankProjectionDenial,
    InvalidInput,
    worth_query_host::facade::Disposition::CorrectInput,
    Aggregate; EntityResolution
);

impl From<WorthQueryInvariantAggregateDenial> for BankProjectionDenial {
    fn from(denial: WorthQueryInvariantAggregateDenial) -> Self {
        Self::Aggregate(denial)
    }
}
