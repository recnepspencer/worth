pub(crate) mod action;
mod builder;
mod endpoint;
mod extract;
mod foreign_routes;
mod framed;
mod inbound;
mod query;
mod radix;
mod request_stream;
mod streaming;

use std::sync::Arc;

use http::Method;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::InstallableProgram;

pub use builder::{HttpRouteBuildError, HttpRpcProgram, WorthHttpRouterBuilder};
pub(crate) use endpoint::{EndpointCall, Route, RouteKind};
pub use extract::{
    HttpExtract, HttpInput, JsonBodyExtractor, PathAndJsonExtractor, PathExtractor, QueryExtractor,
};
pub use framed::{HttpStreamResponse, HttpStreamRoute};
pub use inbound::{HttpInboundOutcome, HttpInboundRoute};
pub(crate) use request_stream::{IncomingBody, StreamingRequestEndpoint};

/// The program explicitly opts each action into its HTTP surface.
pub trait HttpActionRoute<Action>: InstallableProgram {}

/// The program explicitly opts each query into its HTTP surface.
pub trait HttpQueryRoute<Query>: InstallableProgram {}

pub struct WorthHttpRouter<Schema: ApplicationSchema, Program: InstallableProgram<Schema = Schema>>
{
    routes: radix::Radix<Arc<Route<Schema, Program>>>,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpRouter<S, P> {
    pub fn builder() -> WorthHttpRouterBuilder<S, P> {
        WorthHttpRouterBuilder::new()
    }

    pub(crate) fn find(&self, method: &Method, path: &str) -> Option<&Arc<Route<S, P>>> {
        self.routes.find(method, path)
    }
}
