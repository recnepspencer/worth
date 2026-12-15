//! What a [`WorthSso`](super::WorthSso) serves: its issuer, its login page,
//! the sessions it begins and the OAuth clients it answers.
use crate::{
    oidc::OidcClient,
    rp::{ProviderRequest, Transport},
    webauthn::ceremony::RelyingParty,
    Error,
};
use std::{fmt, sync::Arc, time::Duration};

/// A session that `client_id` holds has ended. Deliver `logout_token` to
/// `uri` as the form body `logout_token=<token>` (OpenID Connect
/// Back-Channel Logout 1.0).
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct BackchannelLogout<'a> {
    pub client_id: &'a str,
    pub uri: &'a str,
    pub logout_token: &'a str,
}

type LogoutHook = Arc<dyn Fn(BackchannelLogout<'_>) + Send + Sync>;

/// The settings of one identity provider. Only the issuer is required.
#[derive(Clone)]
pub struct SsoConfig {
    pub(crate) issuer: Box<str>,
    pub(crate) rp: RelyingParty,
    pub(crate) login_ui: Box<str>,
    pub(crate) audience: Box<str>,
    pub(crate) ttl: Duration,
    pub(crate) refresh_ttl: Duration,
    pub(crate) user_verification: bool,
    pub(crate) device_bound: bool,
    pub(crate) clients: Vec<OidcClient>,
    pub(crate) on_logout: Option<LogoutHook>,
    pub(crate) transport: Option<Transport>,
}

impl SsoConfig {
    /// A provider at `issuer`, an `https` origin without a path. Its
    /// passkeys are bound to the issuer's host and origin.
    pub fn new(issuer: &str) -> Result<Self, Error> {
        let authority = issuer
            .strip_prefix("https://")
            .ok_or(Error::InvalidConfig)?;
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b);
        let number = |port: &str| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
        if host.is_empty() || !host.bytes().all(allowed) || !port.is_none_or(number) {
            return Err(Error::InvalidConfig);
        }
        Ok(Self {
            issuer: issuer.into(),
            rp: RelyingParty {
                id: host.into(),
                origin: issuer.into(),
            },
            login_ui: "/login".into(),
            audience: issuer.into(),
            ttl: Duration::from_secs(300),
            refresh_ttl: Duration::from_secs(12 * 3600),
            user_verification: true,
            device_bound: false,
            clients: Vec::new(),
            on_logout: None,
            transport: None,
        })
    }

    /// The page that signs a user in to finish an authorization; it is
    /// sent `?tx=<id>`. Defaults to `/login`.
    #[must_use]
    pub fn login_ui(mut self, page: &str) -> Self {
        self.login_ui = page.into();
        self
    }

    /// The audience of browser sessions' access tokens. Defaults to the
    /// issuer.
    #[must_use]
    pub fn audience(mut self, audience: &str) -> Self {
        self.audience = audience.into();
        self
    }

    /// How long access tokens and whole sessions last. Defaults to five
    /// minutes and twelve hours; an access token lives at most
    /// [`MAX_ACCESS_TTL`](crate::MAX_ACCESS_TTL).
    #[must_use]
    pub fn session_lifetimes(mut self, access: Duration, session: Duration) -> Self {
        (self.ttl, self.refresh_ttl) = (access, session);
        self
    }

    /// Whether signing in and registering need the user verified by
    /// biometric or PIN, not only present. Step-up always does. Defaults
    /// to true.
    #[must_use]
    pub fn user_verification(mut self, required: bool) -> Self {
        self.user_verification = required;
        self
    }

    /// Refuses passkeys that sync between devices: only one bound to its
    /// authenticator registers, signs in or steps up.
    #[must_use]
    pub fn device_bound_passkeys(mut self) -> Self {
        self.device_bound = true;
        self
    }

    #[must_use]
    pub fn client(mut self, client: OidcClient) -> Self {
        self.clients.push(client);
        self
    }

    /// Called once for each client told that one of its sessions ended.
    #[must_use]
    pub fn on_backchannel_logout(
        mut self,
        deliver: impl Fn(BackchannelLogout<'_>) + Send + Sync + 'static,
    ) -> Self {
        self.on_logout = Some(Arc::new(deliver));
        self
    }

    /// Serves sign-in at the external providers the identity home
    /// registers, reaching them through `transport`. A transport may
    /// authenticate this client to a provider's token endpoint.
    #[must_use]
    pub fn federation_transport(
        mut self,
        transport: impl Fn(ProviderRequest<'_>) -> Result<Vec<u8>, Error> + Send + Sync + 'static,
    ) -> Self {
        self.transport = Some(Arc::new(transport));
        self
    }

    pub(crate) fn check(&self) -> Result<(), Error> {
        let page = &*self.login_ui;
        let mut ids: Vec<&str> = self.clients.iter().map(|client| &*client.id).collect();
        ids.sort_unstable();
        let unique = ids.windows(2).all(|pair| pair.first() != pair.get(1));
        let registered = self.clients.iter().all(OidcClient::is_well_formed);
        let lifetimes = !self.ttl.is_zero()
            && self.ttl <= self.refresh_ttl
            && self.ttl <= crate::MAX_ACCESS_TTL;
        if page.is_empty() || page.contains(['?', '#']) || !unique || !registered || !lifetimes {
            return Err(Error::InvalidConfig);
        }
        Ok(())
    }

    pub(crate) fn client_named(&self, id: &str) -> Result<&OidcClient, Error> {
        let found = self.clients.iter().find(|client| *client.id == *id);
        found.ok_or(Error::ClientRefused)
    }
}

impl fmt::Debug for SsoConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SsoConfig")
            .field("issuer", &self.issuer)
            .field("login_ui", &self.login_ui)
            .field("clients", &self.clients)
            .finish_non_exhaustive()
    }
}
