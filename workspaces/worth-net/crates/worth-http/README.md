# WORTH HTTP

Serve an installed `worth_query_host::Home<Program>` through
`worth_http::facade::WorthHttpServer`. Declare the routes with
`WorthHttpRouter::builder()`. Implement `HttpActionRoute<Action>` or
`HttpQueryRoute<Query>` on the program for each exposed intent. Query's schema
bounds still apply to every intent. Use `HttpRpcProgram` to declare the
program's RPC routes under the caller's mount prefix.

Mount liveness and readiness explicitly with `mount_health_probes`.
Configure `HttpAuthentication` with a verifier and the Home's authentication
audience and method. The verifier sees the request metadata and the TLS peer
chain. Query resolves the authenticated identity through the installed
principal registry when executing the operation. For an inbound route,
register its Query-issued verifier with `with_inbound_verifier` before
calling `route_inbound`. The route can explicitly accept anonymous HTTP
callers because its installed verifier authenticates each envelope before
accepting custody.

## Wire contract

- Mutations accept the action's caller-key type in `Idempotency-Key`. Send the
  same key with the same intent to retry. A fresh commit returns 201. A
  resolved retry returns 200, the original `ETag`, and
  `X-Worth-Idempotency-Replayed: true`.
- To condition a Directory write on the current head, send its quoted
  `ETag` in `If-Match` with an idempotency key.
- To read a retained Directory commit, send the commit's `X-Worth-Commit`
  value in `X-Worth-As-Of`. Query selects it within the session's branch
  and the bounded history window. A Memory ETag identifies a commit for the
  life of that Home.
- Branch headers are denied by default. Select
  `BranchHeaderPolicy::AllowNamedBranches` to let callers request a named
  branch through the session's branch disclosure authority.
- Problem responses use `application/problem+json`. The default
  `HttpDisclosurePosture::HideExistence` uses one representation for
  denied access and missing resources.

## Serving and shutdown

Call `listen` on a Tokio runtime. Plaintext requires a loopback address
unless explicitly enabled. `HttpTlsPolicy::Tls13` takes a rustls server
configuration and serves HTTP/1.1 and HTTP/2 through ALPN. The generic
`serve_io` entry uses the same connection and request paths.

Connection and request limits are shared across every entry point of the
server. Declared oversized bodies are refused before polling the body.
Unknown-length uploads are consumed through a capped body reader after
authentication. A cancellation holds its admission slot until synchronous
work releases it.

Call `server.handle().graceful_shutdown(grace).await` to fence admission,
drain HTTP connections, and close the Home through the public Query close
boundary. Late requests reaching the HTTP service receive a retryable 503.
Hyper also closes or refuses new streams as its wire drain takes effect.
If grace expires, outstanding requests are cancelled and a subsequent call
can await settlement. Home close refusals return the retained Query owner.
