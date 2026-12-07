//! What an environment fork sends to the outside: nothing it did not commit,
//! and nothing at all unless its recorded isolation sends effects. Decided by
//! the fork's branch, on both media, across execution and reopening.
mod inbound_contact;
mod isolation;
mod listing;
mod reopening_isolation;
mod scoped_authority;
mod scoped_effects;
mod transport_custody;
use super::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use worth_query_host::facade::{
    application_entry::{
        WorthQueryApplicationMutationOutcome, WorthQueryApplicationRequestMutationDenial,
    },
    forks::{AuthContext, Fork, ForkDenial, ForkSpec, OutboundPosture, Sandboxed},
    primary_graph::{
        WorthQueryExternalDispatchRequest, WorthQueryExternalEffectTransport,
        WorthQueryExternalTransportOutcome as Outcome,
    },
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryHostSession,
};
use worth_query_testkit_host::facade::host::dispatch_home::{
    self as dispatch, notify::NotifyAccountBalance, schema::DispatchHomeSchema, DispatchHomeProgram,
};

type DispatchHome = WorthQueryApplicationHome<DispatchHomeSchema, DispatchHomeProgram>;
type DispatchSession<'a> = WorthQueryHostSession<'a, DispatchHomeSchema, DispatchHomeProgram>;
type Sandbox = Fork<DispatchHomeProgram, Sandboxed>;

/// The external owner: it completes and remembers every effect that reaches
/// it, and the environment each one came from.
#[derive(Default)]
struct ProviderSpy {
    contacts: Mutex<Vec<[u8; 32]>>,
    origins: Mutex<Vec<Option<worth_foundational::facade::HomeIncarnationDomain>>>,
}

impl ProviderSpy {
    fn contacts(&self) -> Vec<[u8; 32]> {
        self.contacts.lock().unwrap().clone()
    }

    /// The environment of each contact, in contact order; `None` is production.
    fn origins(&self) -> Vec<Option<worth_foundational::facade::HomeIncarnationDomain>> {
        self.origins.lock().unwrap().clone()
    }
}

impl WorthQueryExternalEffectTransport for ProviderSpy {
    fn dispatch(&self, request: WorthQueryExternalDispatchRequest<'_>) -> Outcome {
        self.contacts
            .lock()
            .unwrap()
            .push(*request.correlation_token());
        self.origins.lock().unwrap().push(request.environment());
        Outcome::Completed
    }
}

/// One dispatching Home on one medium, and what its provider received.
struct World {
    home: DispatchHome,
    spy: Arc<ProviderSpy>,
    handlers: Arc<AtomicUsize>,
    path: Option<PathBuf>,
}

/// Run `court` on both media, on Homes whose provider is not attached yet.
fn before_any_provider(court: impl Fn(World)) {
    for path in [None, Some(dispatch::location())] {
        let handlers = Arc::default();
        court(World {
            home: open_home(path.as_deref(), true, &handlers),
            spy: Arc::default(),
            handlers,
            path,
        });
    }
}

/// Run `court` once on a Memory Home and once on a Directory Home.
fn on_each_medium(court: impl Fn(World)) {
    for path in [None, Some(dispatch::location())] {
        court(World::open(path, true, Arc::default()));
    }
}

impl World {
    fn open(path: Option<PathBuf>, seed: bool, handlers: Arc<AtomicUsize>) -> Self {
        let world = Self {
            home: open_home(path.as_deref(), seed, &handlers),
            spy: Arc::default(),
            handlers,
            path,
        };
        world.attach_provider();
        world
    }

    fn attach_provider(&self) {
        self.home
            .primary_graph()
            .install_external_effect_transport(self.spy.clone())
            .expect("the provider installs once");
    }

    fn session(&self) -> DispatchSession<'_> {
        self.home.session(self.principal())
    }

    fn principal(
        &self,
    ) -> worth_query_host::facade::admission::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal<
        DispatchHomeSchema,
    >{
        identity::inspection_authentication::authenticate(
            self.home.primary_graph().installed_schema(),
            &pending_support::scope().1,
        )
    }

    fn auth(&self) -> AuthContext<DispatchHomeSchema> {
        AuthContext::new(self.principal(), &pending_support::scope().1)
    }

    fn sandbox(&self, name: &str, outbound: OutboundPosture) -> Sandbox {
        self.session()
            .branches()
            .fork_environment(ForkSpec::sandbox(name).outbound(outbound))
            .expect("the account's owner forks its Home")
    }

    /// Commit one notifying mutation on the session's branch. Returns the
    /// effect and why the Home did not send it.
    fn notify(
        &self,
        session: &DispatchSession<'_>,
        key: u64,
        balance: u64,
    ) -> ([u8; 32], Option<String>) {
        emitted(
            self.attempt(session, key, balance)
                .expect("the notifying mutation is admitted"),
        )
    }

    /// Commit one auditing mutation on the session's branch: its effect is a
    /// class of its own. Returns the effect and why the Home did not send it.
    fn audit(
        &self,
        session: &DispatchSession<'_>,
        key: u64,
        balance: u64,
    ) -> ([u8; 32], Option<String>) {
        let scope = pending_support::scope().1;
        emitted(
            session
                .request(&scope)
                .advanced()
                .mutate(dispatch::audit::NotifyAccountAudit { balance })
                .without_source()
                .idempotency(&key)
                .execute_in_program(
                    self.home.runtime(),
                    worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
                )
                .expect("the auditing mutation is admitted"),
        )
    }

    fn attempt(
        &self,
        session: &DispatchSession<'_>,
        key: u64,
        balance: u64,
    ) -> Result<
        WorthQueryApplicationMutationOutcome<(), u64>,
        WorthQueryApplicationRequestMutationDenial,
    > {
        let scope = pending_support::scope().1;
        session
            .request(&scope)
            .advanced()
            .mutate(NotifyAccountBalance { balance })
            .without_source()
            .idempotency(&key)
            .execute_in_program(
                self.home.runtime(),
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
    }

    fn notify_in(&self, fork: &Sandbox, key: u64, balance: u64) -> ([u8; 32], Option<String>) {
        let principal = self.principal();
        let session = fork
            .session(&principal, &pending_support::scope().1)
            .expect("an open fork admits its creator");
        self.notify(&session, key, balance)
    }

    /// What the sandbox kept, and what it inherited.
    fn kept(&self, fork: &Sandbox) -> (Vec<([u8; 32], Vec<u8>)>, Vec<[u8; 32]>) {
        let principal = self.principal();
        let session = fork
            .session(&principal, &pending_support::scope().1)
            .expect("an open fork admits its creator");
        let outbound = fork
            .captured_outbound(&session)
            .expect("its creator reads what a sandbox kept");
        (
            outbound
                .effects()
                .iter()
                .map(|effect| (*effect.correlation_token(), effect.payload().to_vec()))
                .collect(),
            outbound
                .quarantined()
                .iter()
                .map(|effect| *effect.correlation_token())
                .collect(),
        )
    }

    /// Reopen a Directory Home, closed first or dropped as a crash leaves it,
    /// with a provider that has received nothing. A Memory Home stays open.
    fn reopened(self, closed: bool) -> Self {
        let Some(path) = self.path else {
            return self;
        };
        if closed {
            let lease = checkpoint_capture::lease(128 * 1024 * 1024);
            self.home
                .close(&worth_execution::ExecutionRequest::leased(&lease))
                .unwrap_or_else(|refused| panic!("the Home closes: {refused:?}"))
                .reclaim();
        } else {
            drop(self.home);
        }
        Self::open(Some(path), false, self.handlers)
    }
}

/// The effect one genuine committing mutation emitted, and why its Home did
/// not send it.
fn emitted(outcome: WorthQueryApplicationMutationOutcome<(), u64>) -> ([u8; 32], Option<String>) {
    let WorthQueryApplicationMutationOutcome::Committed { receipt, .. } = outcome else {
        panic!("one genuine emitting commit: {outcome:?}");
    };
    let effect = *receipt
        .dispatch_outbox()
        .expect("the emission is co-committed")
        .correlation()
        .bytes();
    let refused = receipt
        .external_dispatch_preparation_denial()
        .map(|denial| format!("{denial:?}"));
    (effect, refused)
}

fn open_home(path: Option<&Path>, seed: bool, handlers: &Arc<AtomicUsize>) -> DispatchHome {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let location = match path {
        None => WorthQueryApplicationHomeLocation::MemoryOnly,
        Some(path) => WorthQueryApplicationHomeLocation::Directory(path.to_path_buf()),
    };
    let request = dispatch::request_at_location(
        location,
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::clone(handlers),
        seed,
    );
    with_bootstrap_advancement_from_request(
        worth_execution::ExecutionRequest::leased(&lease),
        |phase| request.open_in_advancement(&phase),
    )
    .expect("the real bootstrap execution opens")
    .unwrap_or_else(|refused| reopening::opening_failed("dispatch Home", &refused))
}

fn emit_inbound_notice(
    world: &World,
    fork: &Fork<DispatchHomeProgram, worth_query_host::facade::forks::Live>,
    key: u64,
) -> worth_query_host::facade::primary_graph::ExternalEffectCorrelationIdentity {
    let scope = pending_support::scope().1;
    let principal = world.principal();
    let session = fork.session(&principal, &scope).unwrap();
    commit_inbound_notice(world, &session, key).0
}

fn commit_inbound_notice(
    world: &World,
    session: &DispatchSession<'_>,
    key: u64,
) -> (
    worth_query_host::facade::primary_graph::ExternalEffectCorrelationIdentity,
    Option<worth_query_host::facade::primary_graph::WorthQueryExternalDispatchPreparationDenial>,
) {
    use dispatch::inbound_action::InboundNoticeIntent;
    use worth_query_host::facade::runtime::ExecutionAllocationPolicy;
    let scope = pending_support::scope().1;
    let outcome = session
        .request(&scope)
        .advanced()
        .mutate(InboundNoticeIntent(8))
        .without_source()
        .idempotency(&key)
        .execute_in_program(
            world.home.runtime(),
            ExecutionAllocationPolicy::SystemAllocation,
        )
        .expect("the fork commits the original outbox");
    let receipt = outcome.receipt().unwrap();
    (
        *receipt.dispatch_outbox().unwrap().correlation(),
        receipt.external_dispatch_preparation_denial(),
    )
}
