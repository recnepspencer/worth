//! [`WorthSso`]: an identity home served over HTTP. The `/auth` routes
//! speak WORTH binary to `createWorthAuth`; the OAuth and OpenID Connect
//! routes speak the JSON and forms their standards fix.
mod auth_routes;
mod config;
mod federation_routes;
mod messages;
mod oauth_routes;
mod reply;
mod scim;

pub use config::{BackchannelLogout, SsoConfig};
pub use scim::{mount_scim_routes, SCIM_AUDIENCE};

use crate::{
    identity::{IdentityHome, KeyCustody, PasskeyAssertion, StepUpAssertion, SubjectId},
    oidc::{logout_token, TokenSubject},
    policy::TokenPolicy,
    rp::ProviderKeys,
    Error, Identity, SsoAuthenticator, SsoStepUpAuthenticator,
};
use bytes::Bytes;
use http::{request::Parts, Method, Response};
use messages::{
    AuthTxComplete, AuthTxView, BrowserSession, CeremonyChallenge, NewPasskey, RecoveryRedeem,
    Redirect, TotpEnroll, TotpSecret, TotpSignIn,
};
use reply::{auth_refused, oauth_refused, require_media, Reply};
use std::sync::Arc;
use worth_http::WorthHttpRouter;
use worth_query_decl::{WorthBinaryValue, WorthProgram};
use worth_query_host::{CancellationToken, Home};

/// An identity provider: passkeys, one-time passwords, recovery codes,
/// step-up and OpenID Connect, kept in one identity home.
///
/// ```no_run
/// # fn mount(home: &worth_query_host::Home<worth_sso::Identity>, kms: &worth_sso::KeyCustody,
/// #     router: &mut worth_http::WorthHttpRouter<bank_program::Bank>) -> Result<(), worth_sso::Error> {
/// use worth_sso::{SsoConfig, WorthSso};
/// let sso = WorthSso::open(home, kms, SsoConfig::new("https://app.example.com")?.login_ui("/login"))?;
/// sso.mount(router)?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct WorthSso(Arc<Sso>);

struct Sso {
    idp: IdentityHome,
    config: SsoConfig,
    /// Each external provider's published keys, when federation is served.
    keys: Option<ProviderKeys>,
}

type Route = fn(&Sso, &Parts, &[u8]) -> Reply;

const BODY: usize = 16 * 1024;
const NONE: usize = 0;

/// Expected request body framing and media type for one SSO route.
#[derive(Clone, Copy)]
enum PostBody {
    /// Empty `POST` body that still requires the binary CSRF media type.
    BinaryEmpty,
    /// Bounded WORTH binary `POST` body (`application/octet-stream`).
    Binary,
    /// Bounded OAuth form `POST` body (`application/x-www-form-urlencoded`).
    Form,
}

impl PostBody {
    const fn max_bytes(self) -> usize {
        match self {
            Self::BinaryEmpty => NONE,
            Self::Binary | Self::Form => BODY,
        }
    }

    fn require_media(self, parts: &Parts) -> Result<(), Error> {
        match self {
            Self::BinaryEmpty | Self::Binary => require_media(parts, true),
            Self::Form => require_media(parts, false),
        }
    }
}

struct RouteRow {
    request: RequestKind,
    path: &'static str,
    handler: Route,
    refused: fn() -> Response<Bytes>,
}
enum RequestKind {
    Get,
    Post(PostBody),
}

const fn get(path: &'static str, handler: Route, refused: fn() -> Response<Bytes>) -> RouteRow {
    RouteRow {
        request: RequestKind::Get,
        path,
        handler,
        refused,
    }
}

const fn post(
    path: &'static str,
    body: PostBody,
    handler: Route,
    refused: fn() -> Response<Bytes>,
) -> RouteRow {
    RouteRow {
        request: RequestKind::Post(body),
        path,
        handler,
        refused,
    }
}

fn oauth_invalid_request() -> Response<Bytes> {
    oauth_refused("invalid_request")
}

fn oauth_invalid_grant() -> Response<Bytes> {
    oauth_refused("invalid_grant")
}

/// Every mounted HTTP route, its method, explicit body kind, handler and
/// one refusal.
const ROUTES: [RouteRow; 20] = [
    post(
        "/auth/passkey/login/begin",
        PostBody::BinaryEmpty,
        auth_routes::login_begin,
        auth_refused,
    ),
    post(
        "/auth/passkey/login/finish",
        PostBody::Binary,
        auth_routes::login_finish,
        auth_refused,
    ),
    post(
        "/auth/passkey/register/begin",
        PostBody::BinaryEmpty,
        auth_routes::register_begin,
        auth_refused,
    ),
    post(
        "/auth/passkey/register/finish",
        PostBody::Binary,
        auth_routes::register_finish,
        auth_refused,
    ),
    post(
        "/auth/totp/enroll",
        PostBody::Binary,
        auth_routes::totp_enroll,
        auth_refused,
    ),
    post(
        "/auth/totp/verify",
        PostBody::Binary,
        auth_routes::totp_verify,
        auth_refused,
    ),
    post(
        "/auth/recovery/redeem",
        PostBody::Binary,
        auth_routes::recovery_redeem,
        auth_refused,
    ),
    post(
        "/auth/stepup/begin",
        PostBody::BinaryEmpty,
        auth_routes::step_up_begin,
        auth_refused,
    ),
    get("/auth/session", auth_routes::session, auth_refused),
    post(
        "/auth/logout",
        PostBody::BinaryEmpty,
        auth_routes::logout,
        auth_refused,
    ),
    get("/auth/tx", auth_routes::tx_view, auth_refused),
    post(
        "/auth/tx/complete",
        PostBody::Binary,
        auth_routes::tx_complete,
        auth_refused,
    ),
    get(
        "/.well-known/openid-configuration",
        oauth_routes::discovery,
        oauth_invalid_request,
    ),
    get(
        "/.well-known/jwks.json",
        oauth_routes::jwks,
        oauth_invalid_request,
    ),
    get(
        "/oauth/authorize",
        oauth_routes::authorize,
        oauth_invalid_request,
    ),
    post(
        "/oauth/authorize",
        PostBody::Form,
        oauth_routes::authorize,
        oauth_invalid_request,
    ),
    post(
        "/oauth/token",
        PostBody::Form,
        oauth_routes::token,
        oauth_invalid_grant,
    ),
    post(
        "/oauth/revoke",
        PostBody::Form,
        oauth_routes::revoke,
        oauth_invalid_request,
    ),
    get("/oauth/logout", oauth_routes::logout, oauth_invalid_request),
    post(
        "/oauth/logout",
        PostBody::Form,
        oauth_routes::logout,
        oauth_invalid_request,
    ),
];

impl WorthSso {
    /// Opens the identity kept in `home`, keys sealed under `custody`.
    pub fn open(
        home: &Home<Identity>,
        custody: &KeyCustody,
        config: SsoConfig,
    ) -> Result<Self, Error> {
        config.check()?;
        let idp =
            IdentityHome::open_with_lifetimes(home.clone(), custody.clone(), config.lifetimes)?;
        let keys = config.transport.clone().map(|transport| {
            ProviderKeys::new(
                transport,
                config.lifetimes.provider_keys,
                config.lifetimes.provider_wait,
            )
        });
        Ok(Self(Arc::new(Sso { idp, config, keys })))
    }

    /// The identity home, to register subjects and issue recovery codes.
    pub fn identity(&self) -> &IdentityHome {
        &self.0.idp
    }

    /// Admits an application's requests carrying a browser session's
    /// access token.
    pub fn authenticator(&self) -> SsoAuthenticator {
        let config = &self.0.config;
        self.0
            .idp
            .authenticator(TokenPolicy::HybridPqOnly, &config.audience)
    }

    /// Verifies step-up assertions with this provider's passkeys. Give it
    /// to the `FreshAuthIssuer` an application's fresh-auth policy trusts,
    /// then [`bind`](SsoStepUpAuthenticator::bind) the application home.
    pub fn step_up_authenticator(&self) -> SsoStepUpAuthenticator {
        self.identity()
            .step_up_authenticator(self.0.config.rp.clone(), self.0.config.device_bound)
    }

    /// Serves every route on `router`.
    pub fn mount<P: WorthProgram>(&self, router: &mut WorthHttpRouter<P>) -> Result<(), Error> {
        for row in ROUTES {
            let sso = Arc::clone(&self.0);
            let (method, limit) = match row.request {
                RequestKind::Get => (Method::GET, NONE),
                RequestKind::Post(body) => (Method::POST, body.max_bytes()),
            };
            let route = row.handler;
            let refused = row.refused;
            let handler = move |parts: &Parts, body: Bytes, _| {
                Ok(match row.request {
                    RequestKind::Get => Ok(()),
                    RequestKind::Post(kind) => kind.require_media(parts),
                }
                .and_then(|()| route(&sso, parts, &body))
                .unwrap_or_else(|_| refused()))
            };
            router
                .protocol_route(method, row.path, limit, handler)
                .map_err(|_| Error::InvalidConfig)?;
        }
        self.mount_federation(router)
    }

    /// Serves sign-in at external providers, when a transport reaches them.
    fn mount_federation<P: WorthProgram>(
        &self,
        router: &mut WorthHttpRouter<P>,
    ) -> Result<(), Error> {
        if self.0.keys.is_none() {
            return Ok(());
        }
        type Federated = fn(&Sso, &Parts, &CancellationToken) -> Reply;
        let federated: [(&'static str, Federated); 2] = [
            (federation_routes::START, federation_routes::start),
            (federation_routes::CALLBACK, federation_routes::callback),
        ];
        for (path, route) in federated {
            let sso = Arc::clone(&self.0);
            let handler = move |parts: &Parts, _: Bytes, _, cancel: &CancellationToken| {
                Ok(route(&sso, parts, cancel).unwrap_or_else(|_| auth_refused()))
            };
            router
                .async_protocol_route(Method::GET, path, NONE, handler)
                .map_err(|_| Error::InvalidConfig)?;
        }
        Ok(())
    }

    /// The TypeScript of `createWorthAuth(base)`, a dependency-free client
    /// of the `/auth` routes, with this build's binary type tags.
    pub fn typescript_client() -> String {
        fn tag<T: WorthBinaryValue>() -> String {
            format!("0x{:016x}n", T::FINGERPRINT.wire_tag())
        }
        [
            ("TAG_CEREMONY", tag::<CeremonyChallenge>()),
            ("TAG_SESSION", tag::<BrowserSession>()),
            ("TAG_ASSERTION", tag::<PasskeyAssertion>()),
            ("TAG_STEP_UP", tag::<StepUpAssertion>()),
            ("TAG_NEW_PASSKEY", tag::<NewPasskey>()),
            ("TAG_TOTP_ENROLL", tag::<TotpEnroll>()),
            ("TAG_TOTP_SECRET", tag::<TotpSecret>()),
            ("TAG_TOTP_SIGN_IN", tag::<TotpSignIn>()),
            ("TAG_RECOVERY", tag::<RecoveryRedeem>()),
            ("TAG_TX_VIEW", tag::<AuthTxView>()),
            ("TAG_TX_COMPLETE", tag::<AuthTxComplete>()),
            ("TAG_REDIRECT", tag::<Redirect>()),
        ]
        .into_iter()
        .fold(include_str!("client.ts").to_owned(), |ts, (name, tag)| {
            ts.replace(name, &tag)
        })
    }
}

impl Sso {
    /// Ends family `id`, if it is active, and tells each client of its
    /// audience that has a back-channel.
    fn end_family(&self, id: [u8; 16]) -> Result<(), Error> {
        if !self.idp.is_family_active(id)? {
            return Ok(());
        }
        let (subject, audience) = self.idp.family_terms(id)?;
        self.idp.logout(id)?;
        let Some(deliver) = &self.config.on_logout else {
            return Ok(());
        };
        let subject = std::str::from_utf8(&subject).map_err(|_| Error::ClaimsRefused)?;
        for client in self
            .config
            .clients
            .iter()
            .filter(|c| *c.audience == *audience)
        {
            let Some(uri) = client.backchannel_logout_uri.as_deref() else {
                continue;
            };
            let about = TokenSubject {
                issuer: &self.config.issuer,
                client_id: &client.id,
                subject,
                family_id: id,
                issued_at: self.idp.now()?,
            };
            let token = logout_token(self.idp.ring(), &about)?;
            deliver(BackchannelLogout {
                client_id: &client.id,
                uri,
                logout_token: &token,
            });
        }
        Ok(())
    }

    /// The native subject `principal_key` names, for the credentials only
    /// a native subject enrolls.
    fn subject(principal_key: &[u8]) -> Result<SubjectId, Error> {
        SubjectId::from_principal_key(principal_key).ok_or(Error::ClaimsRefused)
    }
}
