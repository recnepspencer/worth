use super::*;

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)))
}

/// The cad home's configuration: its declared step-up action bound to
/// [`issuer`], as a home must be to open.
pub fn config() -> HomeConfig {
    config_at(clock())
}

/// [`config`] reading time from `clock`.
pub fn config_at(clock: Arc<dyn worth_query_host::Clock>) -> HomeConfig {
    HomeConfig::new(HOME, clock, worth_query_host::CursorKey::new([7; 32]))
        .action_issuer::<Invoice, _>(issuer())
}

/// A budget of `work_units` work units and `charged_bytes` charged bytes.
pub fn budget(work_units: u64, charged_bytes: u64) -> worth_query_host::ExecutionBudget {
    let ceiling = |ceiling| std::num::NonZeroU64::new(ceiling).expect("a positive ceiling");
    worth_query_host::ExecutionBudget::bounded(ceiling(work_units), ceiling(charged_bytes))
}

pub fn open_on(media: impl Media + 'static, config: HomeConfig) -> Home<Cad> {
    cad(Home::<Cad>::builder(media, config))
        .open()
        .expect("the cad home opens")
        .0
}

pub fn ram_home() -> Home<Cad> {
    open_on(RamMedia::new(&RamDisk::new()), config())
}

pub fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).expect("bounded text")
}

pub fn part(name: &str, x: i64, y: i64) -> Part {
    Part {
        name: text(name),
        x,
        y,
        cost: x * 10,
        notes: text(&format!("{name} bracket steel")),
        revisions: Counter::new(0),
    }
}

/// An editor's session on a fresh RAM home.
pub fn editor_home() -> (Home<Cad>, Session<Cad>) {
    let home = ram_home();
    let editor = principal(&home, "editor", EDITOR);
    for scope in EDITED_ELSEWHERE {
        let label = format!("editor@{}", scope.get());
        grant(&home, (&label, editor), EDITOR, GrantTarget::Scope(scope));
    }
    let session = home.session(editor).expect("a session opens");
    (home, session)
}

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
