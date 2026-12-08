use std::{marker::PhantomData, str::FromStr};

use http::{HeaderMap, Method};
use serde::Serialize;
use worth_query_decl::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_schema::ApplicationSchema,
};
use worth_query_host::{
    facade::{blobs::StagedBlobId, WorthQueryAutoIdempotencyKey, WorthQuerySessionRunDenial},
    InstallableProgram,
};

use crate::{
    protocol::{settle, HttpResponse, IntoHttpProblem, ProblemDetails, ProtocolHeaders},
    router::{
        action::{run_action, validate_action_headers, Binding},
        EndpointCall, HttpInput, HttpRouteBuildError, IncomingBody, RouteKind,
        StreamingRequestEndpoint, WorthHttpRouterBuilder,
    },
};

mod headers;
mod scanner;
mod staging;
use staging::MultipartStagingGuard;

/// Limits on a multipart action's file parts and per-part headers.
/// The server's JSON body limit bounds the one `command` part.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MultipartPartLimits {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_file_bytes: u64,
    pub max_part_header_bytes: usize,
}

impl Default for MultipartPartLimits {
    fn default() -> Self {
        Self {
            max_files: 8,
            max_file_bytes: 256 * 1024 * 1024,
            max_total_file_bytes: 256 * 1024 * 1024,
            max_part_header_bytes: 8 * 1024,
        }
    }
}

/// An uploaded part whose staging can be attached by the route's action.
pub struct MultipartFile {
    pub name: String,
    pub filename: Option<String>,
    pub staging: StagedBlobId,
}

/// Inputs to a multipart action extractor. `command.body` contains JSON.
pub struct MultipartInput<'a> {
    pub command: HttpInput<'a>,
    pub files: &'a [MultipartFile],
}

type Key<S, A> = <Binding<S, A> as ApplicationMutationBinding<S>>::IdempotencyKey;

struct MultipartAction<A, E> {
    extract: E,
    limits: MultipartPartLimits,
    action: PhantomData<fn() -> A>,
}

impl<S, P, A, E> StreamingRequestEndpoint<S, P> for MultipartAction<A, E>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    A: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
    E: Fn(MultipartInput<'_>) -> Result<A, ProblemDetails> + Send + Sync + 'static,
    Binding<S, A>: BranchedMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Result: Serialize,
    <Binding<S, A> as ApplicationMutationBinding<S>>::Denial: IntoHttpProblem,
    <Binding<S, A> as ApplicationMutationBinding<S>>::ScopeBinding:
        ApplicationMutationScopeResolution<
            S,
            <Binding<S, A> as ApplicationMutationBinding<S>>::PrincipalIdentity,
        >,
    Key<S, A>: WorthQueryAutoIdempotencyKey + FromStr,
{
    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails> {
        validate_action_headers::<S, A>(headers)
    }

    fn execute(
        &self,
        call: EndpointCall<'_, S, P>,
        headers: &HeaderMap,
        mut body: IncomingBody<'_>,
        max_json_bytes: usize,
    ) -> Result<HttpResponse, ProblemDetails> {
        let boundary = headers::boundary(headers)?;
        let session = call.session()?;
        let mut staging = MultipartStagingGuard::open(&session, self.limits, call.disclosure)?;
        let command = staging.read(boundary.as_bytes(), || body.next(), max_json_bytes)?;
        let intent = (self.extract)(MultipartInput {
            command: HttpInput {
                body: &command,
                ..call.input()
            },
            files: staging.files(),
        })?;
        let result = run_action(&session, call.headers, intent)?;
        match &result {
            Ok(commit) => staging.committed(commit.receipt().attached_blobs()),
            Err(WorthQuerySessionRunDenial::AlreadyCommitted(receipt)) => {
                staging.committed(receipt.attached_blobs());
            }
            Err(WorthQuerySessionRunDenial::RecoveredCommitted(receipt)) => {
                staging.committed(receipt.attached_blobs());
            }
            _ => {}
        }
        Ok(settle(result, call.disclosure))
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpRouterBuilder<S, P> {
    /// Stage multipart file parts and execute one installed action.
    ///
    /// The form carries one part named `command` and at least one file part.
    /// The extractor constructs the action from the bounded JSON and staging
    /// identifiers. Attachments become visible through the action's commit.
    ///
    /// ```
    /// use http::Method;
    /// use worth_http::facade::{
    ///     HttpActionRoute, MultipartInput, MultipartPartLimits, ProblemDetails, WorthHttpRouter
    /// };
    /// use worth_query_decl::facade::application_operation::{
    ///     ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
    ///     BranchedMutationBinding, NoApplicationMutationSource,
    /// };
    /// use worth_query_host::{facade::WorthQueryAutoIdempotencyKey, InstallableProgram};
    /// # type Binding<P, A> = <A as ApplicationMutationIntent<<P as InstallableProgram>::Schema>>::Binding;
    /// # type S<P> = <P as InstallableProgram>::Schema;
    /// # fn routes<P, A>(extract: fn(MultipartInput<'_>) -> Result<A, ProblemDetails>)
    /// # where
    /// #     P: InstallableProgram + HttpActionRoute<A>,
    /// #     A: ApplicationMutationIntent<P::Schema> + Clone + Send + Sync + 'static,
    /// #     Binding<P, A>: BranchedMutationBinding<P::Schema, SourceExpectation = NoApplicationMutationSource>,
    /// #     <Binding<P, A> as ApplicationMutationBinding<S<P>>>::Input: Clone + Send + Sync,
    /// #     <Binding<P, A> as ApplicationMutationBinding<S<P>>>::Result: serde::Serialize,
    /// #     <Binding<P, A> as ApplicationMutationBinding<S<P>>>::Denial: worth_http::facade::IntoHttpProblem,
    /// #     <Binding<P, A> as ApplicationMutationBinding<S<P>>>::IdempotencyKey:
    /// #         WorthQueryAutoIdempotencyKey + std::str::FromStr,
    /// #     <Binding<P, A> as ApplicationMutationBinding<S<P>>>::ScopeBinding:
    /// #         ApplicationMutationScopeResolution<S<P>,
    /// #             <Binding<P, A> as ApplicationMutationBinding<S<P>>>::PrincipalIdentity>,
    /// # {
    /// let router = WorthHttpRouter::<P::Schema, P>::builder()
    ///     .route_multipart_action(Method::POST, "/assets", MultipartPartLimits::default(), extract)
    ///     .build()
    ///     .unwrap();
    /// # let _ = router;
    /// # }
    /// ```
    pub fn route_multipart_action<A, E>(
        mut self,
        method: Method,
        path: &str,
        limits: MultipartPartLimits,
        extract: E,
    ) -> Self
    where
        P: crate::router::HttpActionRoute<A>,
        A: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
        E: Fn(MultipartInput<'_>) -> Result<A, ProblemDetails> + Send + Sync + 'static,
        Binding<S, A>: BranchedMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
        <Binding<S, A> as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
        <Binding<S, A> as ApplicationMutationBinding<S>>::Result: Serialize,
        <Binding<S, A> as ApplicationMutationBinding<S>>::Denial: IntoHttpProblem,
        <Binding<S, A> as ApplicationMutationBinding<S>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                S,
                <Binding<S, A> as ApplicationMutationBinding<S>>::PrincipalIdentity,
            >,
        Key<S, A>: WorthQueryAutoIdempotencyKey + FromStr,
    {
        if !(2..=scanner::CHUNK_BYTES).contains(&limits.max_part_header_bytes)
            || limits.max_files == 0
        {
            self.error
                .get_or_insert(HttpRouteBuildError::InvalidMultipartLimits);
        }
        self.push(
            method,
            path,
            RouteKind::StreamingRequest(Box::new(MultipartAction {
                extract,
                limits,
                action: PhantomData,
            })),
        )
    }
}
