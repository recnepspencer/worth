use std::{marker::PhantomData, num::NonZeroUsize};

use http::StatusCode;
use serde::Serialize;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{WorthQuerySessionQuery, WorthQueryUserFacingRefusal},
    InstallableProgram,
};

use super::{
    endpoint::{Endpoint, EndpointCall},
    HttpExtract,
};
use crate::protocol::{json, HttpResponse, ProblemDetails, ProtocolHeaders};

pub(super) struct QueryEndpoint<Q, E> {
    extractor: E,
    intent: PhantomData<fn() -> Q>,
}

impl<Q, E> QueryEndpoint<Q, E> {
    pub(super) fn new(extractor: E) -> Self {
        Self {
            extractor,
            intent: PhantomData,
        }
    }
}

impl<S, P, Q, E> Endpoint<S, P> for QueryEndpoint<Q, E>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    Q: WorthQuerySessionQuery<S> + 'static,
    Q::Row: Serialize,
    E: HttpExtract<Q>,
{
    fn reads_body(&self) -> bool {
        E::READS_BODY
    }

    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails> {
        if headers.head.is_some() || headers.key.is_some() {
            return Err(ProblemDetails::bad_request());
        }
        Ok(())
    }

    fn execute(&self, call: EndpointCall<'_, S, P>) -> Result<HttpResponse, ProblemDetails> {
        let intent = self.extractor.extract(call.input())?;
        let session = call.session()?;
        let rows = match call.headers.as_of {
            Some(commit) => {
                const HISTORY_WORK: NonZeroUsize = NonZeroUsize::new(1024).unwrap();
                session
                    .snapshot_at_recorded_commit(commit, HISTORY_WORK)
                    .map_err(|denial| ProblemDetails::from_report(&denial, call.disclosure))?
                    .query(intent)
            }
            None => session.query(intent),
        }
        .map_err(|denial| ProblemDetails::from_summary(denial.user_summary(), call.disclosure))?;
        Ok(json(StatusCode::OK, &rows))
    }
}
