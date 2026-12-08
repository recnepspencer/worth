use std::{marker::PhantomData, str::FromStr};

use serde::Serialize;
use worth_query_decl::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_schema::ApplicationSchema,
};
use worth_query_host::{
    facade::{WorthQueryAutoIdempotencyKey, WorthQuerySessionCommit, WorthQuerySessionRunDenial},
    InstallableProgram, Session,
};

use super::{
    endpoint::{Endpoint, EndpointCall},
    HttpExtract,
};
use crate::protocol::{settle, HttpResponse, IntoHttpProblem, ProblemDetails, ProtocolHeaders};

pub(super) struct ActionEndpoint<A, E> {
    extractor: E,
    intent: PhantomData<fn() -> A>,
}

impl<A, E> ActionEndpoint<A, E> {
    pub(super) fn new(extractor: E) -> Self {
        Self {
            extractor,
            intent: PhantomData,
        }
    }
}

pub(crate) type Binding<S, A> = <A as ApplicationMutationIntent<S>>::Binding;
type Key<S, A> = <Binding<S, A> as ApplicationMutationBinding<S>>::IdempotencyKey;
type ActionResult<S, A> = Result<
    WorthQuerySessionCommit<<Binding<S, A> as ApplicationMutationBinding<S>>::Result>,
    WorthQuerySessionRunDenial<<Binding<S, A> as ApplicationMutationBinding<S>>::Denial>,
>;

impl<S, P, A, E> Endpoint<S, P> for ActionEndpoint<A, E>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    A: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    E: HttpExtract<A>,
    Binding<S, A>: BranchedMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    Key<S, A>: WorthQueryAutoIdempotencyKey + FromStr,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Result: Serialize,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Denial: IntoHttpProblem,
    <Binding<S, A> as ApplicationMutationBinding<S>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            S,
            <Binding<S, A> as ApplicationMutationBinding<S>>::PrincipalIdentity,
        >,
{
    fn reads_body(&self) -> bool {
        E::READS_BODY
    }

    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails> {
        validate_action_headers::<S, A>(headers)
    }

    fn execute(&self, call: EndpointCall<'_, S, P>) -> Result<HttpResponse, ProblemDetails> {
        let intent = self.extractor.extract(call.input())?;
        let session = call.session()?;
        let result = run_action(&session, call.headers, intent)?;
        Ok(settle(result, call.disclosure))
    }
}

pub(crate) fn validate_action_headers<S, A>(headers: &ProtocolHeaders) -> Result<(), ProblemDetails>
where
    S: ApplicationSchema,
    A: ApplicationMutationIntent<S>,
    Key<S, A>: FromStr,
{
    if headers.as_of.is_some() || (headers.head.is_some() && headers.key.is_none()) {
        return Err(ProblemDetails::bad_request());
    }
    parse_key::<S, A>(headers).map(|_| ())
}

pub(crate) fn run_action<S, P, A>(
    session: &Session<'_, P>,
    headers: &ProtocolHeaders,
    intent: A,
) -> Result<ActionResult<S, A>, ProblemDetails>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    A: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    Binding<S, A>: BranchedMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    Key<S, A>: WorthQueryAutoIdempotencyKey + FromStr,
    <Binding<S, A> as ApplicationMutationBinding<S>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            S,
            <Binding<S, A> as ApplicationMutationBinding<S>>::PrincipalIdentity,
        >,
{
    Ok(match (parse_key::<S, A>(headers)?, headers.head) {
        (Some(key), Some(head)) => session.run_with_key_at_head(intent, &key, head),
        (Some(key), None) => session.run_with_key(intent, &key),
        (None, _) => session.run(intent),
    })
}

fn parse_key<S, A>(headers: &ProtocolHeaders) -> Result<Option<Key<S, A>>, ProblemDetails>
where
    S: ApplicationSchema,
    A: ApplicationMutationIntent<S>,
    Key<S, A>: FromStr,
{
    headers
        .key
        .as_deref()
        .map(str::parse)
        .transpose()
        .map_err(|_| ProblemDetails::bad_request())
}
