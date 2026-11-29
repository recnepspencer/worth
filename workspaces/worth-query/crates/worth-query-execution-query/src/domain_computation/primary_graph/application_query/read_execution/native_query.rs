//! Adapt Native plan refusals and Query's additional per-read work account.
use super::{
    read_execution_denial, relational_read_denial,
    WorthQueryApplicationReadExecutionDenial as Denial,
    WorthQueryApplicationReadExecutionDenialKind as Kind,
};
use worth_foundational::{
    expression_api::ExpressionDenialFamily,
    facade::{
        AspectFieldLocator, AspectKey, CanonicalFieldPath, FieldKey, LocatorAuthority,
        ScalarAspectType,
    },
};
use worth_relational::facade::{
    runtime::{QueryField, QueryPlanDenial},
    transactions::RelationalExecutionDenialCause as Cause,
};

pub fn field(
    aspect: &AspectKey,
    key: &FieldKey,
    family: ScalarAspectType,
    optional: bool,
) -> QueryField {
    QueryField {
        locator: AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            aspect.clone(),
            CanonicalFieldPath::single(key.clone()),
        ),
        family,
        optional,
    }
}

pub fn execute<ResultRows>(
    subject: &str,
    run: impl FnOnce(&mut dyn FnMut(u64) -> Result<(), Cause>) -> Result<ResultRows, QueryPlanDenial>,
    mut admit: impl FnMut(usize) -> Result<(), Denial>,
) -> Result<ResultRows, Denial> {
    let mut query_denial = None;
    let result = run(&mut |units| {
        let units = usize::try_from(units).map_err(|_| Cause::WorkCounterOverflow)?;
        admit(units).map_err(|denial| {
            let cause = match denial.kind() {
                Kind::Cancelled => Cause::Cancelled,
                Kind::DeadlineExceeded => Cause::DeadlineElapsed,
                _ => Cause::WorkExhausted,
            };
            query_denial = Some(denial);
            cause
        })
    });
    result.map_err(|denial| {
        query_denial.unwrap_or_else(|| match denial {
            QueryPlanDenial::Execution(cause) => relational_read_denial(cause, subject),
            QueryPlanDenial::RelatedCandidateLimit => {
                read_execution_denial(Kind::WorkLimitExceeded, subject)
            }
            QueryPlanDenial::InvalidCursor => {
                read_execution_denial(Kind::ContinuationBoundaryRejected, subject)
            }
            QueryPlanDenial::Expression(denial)
                if denial.family() == ExpressionDenialFamily::ResourceExceeded =>
            {
                read_execution_denial(Kind::WorkLimitExceeded, subject)
            }
            QueryPlanDenial::Unavailable | QueryPlanDenial::Expression(_) => {
                read_execution_denial(Kind::ProjectionUnavailable, subject)
            }
        })
    })
}
