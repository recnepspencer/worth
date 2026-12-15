use crate::Error;
use worth_query_host::PurposeId;

/// A registered OAuth client: a public client, so every code exchange is
/// bound by S256 PKCE to the request that began it.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct OidcClient {
    pub(crate) id: Box<str>,
    pub(crate) redirect_uris: Vec<Box<str>>,
    pub(crate) post_logout_redirect_uris: Vec<Box<str>>,
    /// Each scope it may request, and the purpose it confines tokens to.
    pub(crate) scopes: Vec<(Box<str>, Option<PurposeId>)>,
    pub(crate) audience: Box<str>,
    pub(crate) backchannel_logout_uri: Option<Box<str>>,
}

impl OidcClient {
    /// A client that redirects to `redirect_uri`, byte for byte, and whose
    /// tokens are for an audience of its own id.
    pub fn new(id: &str, redirect_uri: &str) -> Self {
        Self {
            id: id.into(),
            redirect_uris: vec![redirect_uri.into()],
            post_logout_redirect_uris: Vec::new(),
            scopes: vec![("openid".into(), None)],
            audience: id.into(),
            backchannel_logout_uri: None,
        }
    }

    #[must_use]
    pub fn redirect_uri(mut self, uri: &str) -> Self {
        self.redirect_uris.push(uri.into());
        self
    }

    /// Lets the client request `scope`; a token granted it acts only for
    /// `purpose`, when one is named. Naming a scope again, `openid`
    /// included, replaces its purpose.
    #[must_use]
    pub fn scope(mut self, scope: &str, purpose: Option<PurposeId>) -> Self {
        match self.scopes.iter_mut().find(|(name, _)| **name == *scope) {
            Some((_, confines)) => *confines = purpose,
            None => self.scopes.push((scope.into(), purpose)),
        }
        self
    }

    #[must_use]
    pub fn audience(mut self, audience: &str) -> Self {
        self.audience = audience.into();
        self
    }

    #[must_use]
    pub fn post_logout_redirect_uri(mut self, uri: &str) -> Self {
        self.post_logout_redirect_uris.push(uri.into());
        self
    }

    /// Where the client hears that a session it holds ended.
    #[must_use]
    pub fn backchannel_logout_uri(mut self, uri: &str) -> Self {
        self.backchannel_logout_uri = Some(uri.into());
        self
    }

    /// A non-empty id, scope names that are single non-empty words, and
    /// return pages that are non-empty and carry no fragment.
    pub(crate) fn is_well_formed(&self) -> bool {
        let page = |uri: &str| !uri.is_empty() && !uri.contains('#');
        let word = |name: &str| !name.is_empty() && !name.contains(char::is_whitespace);
        !self.id.is_empty()
            && self.scopes.iter().all(|(name, _)| word(name))
            && self.redirect_uris.iter().all(|uri| page(uri))
            && self.post_logout_redirect_uris.iter().all(|uri| page(uri))
    }

    /// The purpose a space-separated `scope` request confines tokens to.
    /// It must ask for `openid`, name only registered scopes, and confine
    /// to one purpose at most, since a token carries one.
    pub(crate) fn purpose_of(&self, scope: &str) -> Result<Option<PurposeId>, Error> {
        let mut purpose = None;
        let mut openid = false;
        for asked in scope.split(' ') {
            let (_, confines) = self
                .scopes
                .iter()
                .find(|(name, _)| **name == *asked)
                .ok_or(Error::ClientRefused)?;
            openid |= asked == "openid";
            match (purpose, *confines) {
                (Some(a), Some(b)) if a != b => return Err(Error::ClientRefused),
                (None, Some(b)) => purpose = Some(b),
                (Some(_) | None, Some(_) | None) => {}
            }
        }
        openid.then_some(purpose).ok_or(Error::ClientRefused)
    }
}
