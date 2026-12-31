use super::*;

/// Codes that authenticate any request, observed at the fixture's instant.
pub struct Codes;

impl FreshAuthenticator for Codes {
    type Credential = u64;

    fn authenticate(&self, _: FreshAuthRequest<'_>, nonce: &u64) -> Option<AuthenticatedEvent> {
        Some(AuthenticatedEvent::new(
            *nonce,
            Timestamp::from_unix_micros(1_000_000),
        ))
    }
}

pub fn issuer() -> &'static FreshAuthIssuer<Codes> {
    static ISSUER: OnceLock<FreshAuthIssuer<Codes>> = OnceLock::new();
    ISSUER.get_or_init(|| FreshAuthIssuer::new(Codes))
}

/// A home whose reveals and protected actions need a fresh, single-use
/// proof from [`issuer`].
pub fn guarded_home() -> Home<Cad> {
    let policy = AuthChallengePolicy::new(60_000_000)
        .trusting(issuer())
        .single_use();
    open_on(RamMedia::new(&RamDisk::new()), config().fresh_auth(policy))
}
