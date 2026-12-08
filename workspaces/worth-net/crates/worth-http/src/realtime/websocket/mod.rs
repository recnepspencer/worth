mod frame;
mod handshake;
mod reactor;

use std::{collections::BTreeMap, sync::Arc};

use bytes::Bytes;
use http::{header, request::Parts, Response, StatusCode};
use http_body_util::Full;
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::InstallableProgram;

use super::{fixed, LiveStreamPolicy, StreamContext, WebSocketSubprotocol, WireResponse};
use crate::{
    protocol::{HttpDisclosurePosture, ProblemDetails},
    server::Phase,
};

pub(crate) type SocketSources<P> = BTreeMap<String, Arc<dyn super::SourceFactory<P>>>;

pub(crate) struct SocketRoute<P: InstallableProgram> {
    pub(crate) subprotocol: WebSocketSubprotocol,
    pub(crate) policy: LiveStreamPolicy,
    pub(crate) sources: Arc<SocketSources<P>>,
}

impl<S, P> SocketRoute<P>
where
    S: ApplicationSchema + 'static,
    P: InstallableProgram<Schema = S> + 'static,
{
    pub(crate) fn open(
        &self,
        context: StreamContext<S, P>,
        parts: &Parts,
        upgrade: OnUpgrade,
        disclosure: HttpDisclosurePosture,
    ) -> Result<WireResponse, ProblemDetails> {
        let protocol = self.subprotocol.token();
        let accept = match handshake::accept(parts, protocol) {
            Ok(accept) => accept,
            Err(handshake::Refusal::InvalidRequest) => return Err(ProblemDetails::bad_request()),
            Err(handshake::Refusal::UnsupportedVersion) => {
                return Err(ProblemDetails::websocket_version());
            }
        };
        let reactor =
            reactor::Socket::open(context, self.policy, self.sources.clone(), disclosure)?;
        let mut phase = reactor.context.phase();
        let timeout = reactor.context.timeout;
        tokio::spawn(async move {
            let io = tokio::select! {
                biased;
                _ = phase.wait_for(|phase| *phase == Phase::Forced) => return,
                result = tokio::time::timeout(timeout, upgrade) => match result {
                    Ok(Ok(io)) => TokioIo::new(io),
                    _ => return,
                },
            };
            reactor.run(io).await;
        });
        Ok(fixed(
            Response::builder()
                .status(StatusCode::SWITCHING_PROTOCOLS)
                .header(header::UPGRADE, "websocket")
                .header(header::CONNECTION, "Upgrade")
                .header(header::SEC_WEBSOCKET_ACCEPT, accept)
                .header(header::SEC_WEBSOCKET_PROTOCOL, protocol)
                .body(Full::new(Bytes::new()))
                .expect("static WebSocket handshake"),
        ))
    }
}
