//! Retrying custody keeps the actual Directory owner and its original close funding.

use super::*;
use worth_execution::ExecutionRequest;

/// Outcome of retrying an opening's original Query custody admission.
pub enum HomeCustodyRetry<Schema: ApplicationSchemaComposition, Program> {
    NotApplicable(WorthQueryApplicationHomeOpenRefused<Schema, Program>),
    Readmitted(WorthQueryApplicationHomeOpenRefused<Schema, Program>),
    Refused {
        opening: WorthQueryApplicationHomeOpenRefused<Schema, Program>,
        cause: QueryHomeCustodyReadmissionDenial,
    },
}

impl<Schema: ApplicationSchemaComposition, Program: 'static>
    WorthQueryApplicationHomeOpenRefused<Schema, Program>
{
    /// Retry the original custody admission without exposing the unadmitted
    /// service. Even successful custody readmission retains the opening for close.
    pub fn retry_custody(self, execution: &ExecutionRequest<'_, '_>) -> HomeCustodyRetry<Schema, Program> {
        let Self { phase, funding } = self;
        let OpenFailure::CustodyReadmission { query, home, cause } = *phase else {
            return HomeCustodyRetry::NotApplicable(Self { phase, funding });
        };
        let (query, refused) = match query.readmit_custody(execution) {
            Ok(readmitted) => (readmitted.consume(|query| query), None),
            Err(refused) => {
                let (query, cause) = refused.into_parts();
                (query, Some(cause))
            }
        };
        let opening = Self {
            phase: Box::new(OpenFailure::CustodyReadmission { query, home, cause }),
            funding,
        };
        match refused {
            Some(cause) => HomeCustodyRetry::Refused { opening, cause },
            None => HomeCustodyRetry::Readmitted(opening),
        }
    }
}
