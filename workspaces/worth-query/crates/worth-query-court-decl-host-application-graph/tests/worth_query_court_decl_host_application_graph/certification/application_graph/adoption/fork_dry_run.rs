//! A migration tried on a fork happens there once or not at all, sends
//! nothing, and leaves the Home it was forked from on its own program.
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_contribution::with_bootstrap_advancement_from_request,
    application_entry::{
        WorthQueryApplicationProgramMigrationPreparationOutcome as Prepared,
        WorthQueryApplicationRequestExt,
    },
    application_installation::{
        ApplicationBuildIdentity, WorthQueryApplicationProgramRoster, WorthQueryProgramOwner,
    },
    forks::{AuthContext, DryRunOnly, Fork, ForkDenial, ForkSpec, MigrationPlan, Sandboxed},
    primary_graph::{
        WorthQueryExternalDispatchRequest, WorthQueryExternalEffectTransport,
        WorthQueryExternalTransportOutcome,
    },
    product::WorthQueryProductBranch,
    runtime::ExecutionAllocationPolicy,
    WorthQueryApplicationHome, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
};
use worth_query_testkit_document_retention::facade::document_retention_model::{
    actor_generation::validated_actor_program,
    host::{host_limits, seed_host},
    model_lifecycle::validated_model_lifecycle_program,
    operator_identity::{authenticate_operator, request_scope},
    presented_request::set_retention,
    programs::{
        validated_first_program, validated_second_program, RetentionProgramP0, RetentionProgramP1,
    },
    readback::read_retention,
    retention_entry::{SetRetentionIntent, DOCUMENT_IDENTITY},
    schema::{DocumentRetentionSchema, SetRetentionInput},
    settled_verdict::{settle, RetentionVerdict},
};

type Home = WorthQueryApplicationHome<DocumentRetentionSchema, RetentionProgramP0>;
type Sandbox = Fork<RetentionProgramP0, Sandboxed>;
type DryRun = Fork<RetentionProgramP1, Sandboxed, DryRunOnly>;
type Plan = MigrationPlan<RetentionProgramP0, RetentionProgramP1>;

/// A retention only the first program admits.
const P0_ONLY: u64 = 3;
/// A retention both programs admit.
const SHARED: u64 = 8;
/// A retention only the second program admits.
const P1_ONLY: u64 = 15;

/// Nothing a migration or a fork does may reach it.
#[derive(Default)]
struct ProviderSpy(AtomicUsize);

impl WorthQueryExternalEffectTransport for ProviderSpy {
    fn dispatch(
        &self,
        _: WorthQueryExternalDispatchRequest<'_>,
    ) -> WorthQueryExternalTransportOutcome {
        self.0.fetch_add(1, Ordering::SeqCst);
        WorthQueryExternalTransportOutcome::Completed
    }
}

struct World {
    home: Box<Home>,
    spy: Arc<ProviderSpy>,
    path: Option<PathBuf>,
}

/// Run `court` once on a Memory Home and once on a Directory Home.
fn on_each_medium(court: impl Fn(World)) {
    let directory = worth_query_testkit_host::facade::host::application_home::location();
    for path in [None, Some(directory)] {
        court(World::open(path, true));
    }
}

impl World {
    fn open(path: Option<PathBuf>, initialize: bool) -> Self {
        let lease = worth_query_testkit_host::facade::host::checkpoint_capture::lease(256 << 20);
        let location = match &path {
            None => WorthQueryApplicationHomeLocation::MemoryOnly,
            Some(path) => WorthQueryApplicationHomeLocation::Directory(path.clone()),
        };
        let request = WorthQueryApplicationHomeRequest::new(
            location,
            validated_first_program(),
            WorthQueryApplicationProgramRoster::new()
                .support(validated_second_program())
                .support(validated_actor_program())
                .support(validated_model_lifecycle_program()),
            <DocumentRetentionSchema as worth_query_host::facade::declaration::application_schema::ApplicationSchema>::declaration().unwrap(),
            ((),),
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
            host_limits(WorthQueryAdmissionClock::system()),
            move |phase, graph, schema| {
                assert!(initialize, "an existing Home never initializes");
                seed_host(phase, graph, schema)
            },
        );
        let home = with_bootstrap_advancement_from_request(
            worth_execution::ExecutionRequest::leased(&lease),
            |phase| Box::new(request.open_in_advancement(&phase).unwrap()),
        )
        .unwrap();
        let spy = Arc::new(ProviderSpy::default());
        home.primary_graph()
            .install_external_effect_transport(spy.clone())
            .expect("the provider installs once");
        Self { home, spy, path }
    }

    /// Open what a Directory Home recorded, closed first or lost.
    fn reopened(self, closed: bool) -> Self {
        assert_eq!(self.spy.0.load(Ordering::SeqCst), 0, "nothing was sent");
        let Some(path) = self.path else {
            return self;
        };
        match closed {
            true => {
                let lease =
                    worth_query_testkit_host::facade::host::checkpoint_capture::lease(256 << 20);
                self.home
                    .close(&worth_execution::ExecutionRequest::leased(&lease))
                    .unwrap_or_else(|refused| panic!("the Home closes: {refused:?}"))
                    .reclaim();
            }
            false => drop(self.home),
        }
        Self::open(Some(path), false)
    }

    fn auth(&self) -> AuthContext<DocumentRetentionSchema> {
        let scope = request_scope();
        let principal = authenticate_operator(self.home.primary_graph().installed_schema(), &scope);
        AuthContext::new(principal, &scope)
    }

    fn fork(&self, name: &str) -> Sandbox {
        self.branches(|branches| branches.fork_environment(ForkSpec::sandbox(name)))
            .expect("the document's owner forks")
    }

    fn open_fork(&self, name: &str) -> Result<Sandbox, ForkDenial> {
        self.branches(|branches| branches.open_fork(name))
    }

    fn open_dry_run(&self, name: &str) -> Result<DryRun, ForkDenial> {
        self.branches(|branches| branches.open_dry_run(name))
    }

    fn branches<T>(
        &self,
        ask: impl FnOnce(
            worth_query_host::facade::forks::SessionBranches<'_, '_, RetentionProgramP0>,
        ) -> T,
    ) -> T {
        let scope = request_scope();
        let principal = authenticate_operator(self.home.primary_graph().installed_schema(), &scope);
        ask(self.home.session(principal).branches())
    }

    fn set(&self, branch: WorthQueryProductBranch, days: u64, key: u64) -> RetentionVerdict {
        settle(set_retention(self.home.runtime(), branch, days, key))
    }

    fn read(&self, branch: WorthQueryProductBranch) -> u64 {
        read_retention(self.home.primary_graph(), branch)
    }

    fn main(&self) -> WorthQueryProductBranch {
        self.home.runtime().current_world()
    }
}

/// The fork's own branch, as any of its sessions names it.
fn branch_of<P, Promotion>(
    world: &World,
    fork: &Fork<P, Sandboxed, Promotion>,
) -> WorthQueryProductBranch
where
    P: worth_query_host::InstallableProgram<Schema = DocumentRetentionSchema>,
{
    let scope = request_scope();
    let principal = authenticate_operator(world.home.primary_graph().installed_schema(), &scope);
    fork.session(&principal, &scope)
        .expect("an open fork admits its creator")
        .branch()
}

/// Repair the document to a value the second program admits.
fn repairing() -> Plan {
    MigrationPlan::new(64).migrating(|request, phase, target| {
        match request
            .advanced()
            .mutate(SetRetentionIntent {
                input: SetRetentionInput {
                    identity: DOCUMENT_IDENTITY.to_owned(),
                    retention_days: P1_ONLY,
                },
            })
            .without_source()
            .idempotency(&0x9175_5000)
            .prepare_program_migration(phase, target, ExecutionAllocationPolicy::SystemAllocation)
        {
            Ok(Prepared::Prepared(prepared)) => Ok(prepared),
            Ok(_) => panic!("the repair decides"),
            Err(denial) => Err(Box::new(denial) as _),
        }
    })
}

fn violated(verdict: &RetentionVerdict) -> bool {
    matches!(verdict, RetentionVerdict::RuleViolated { .. })
}

#[test]
fn a_dry_run_runs_the_successor_in_its_fork_and_nowhere_else() {
    on_each_medium(|world| {
        assert_eq!(
            world.set(world.main(), SHARED, 1),
            RetentionVerdict::Performed(SHARED)
        );
        let fork = world.fork("dry-run");
        let (dry_run, report) = fork
            .into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
            .map_err(|(_, denial)| denial)
            .expect("the fork's records satisfy the successor");
        assert!(report.records_checked > 0);
        assert_eq!(report.predecessor, *world.home.runtime().owned_revision());
        assert_ne!(report.program, report.predecessor);
        assert_eq!(report.records_repaired, 0);

        let forked = branch_of(&world, &dry_run);
        assert!(
            violated(&world.set(forked, P0_ONLY, 2)),
            "the successor's rule"
        );
        assert_eq!(
            world.set(forked, P1_ONLY, 3),
            RetentionVerdict::Performed(P1_ONLY)
        );
        assert!(
            violated(&world.set(world.main(), P1_ONLY, 4)),
            "the Home's own rule"
        );
        assert_eq!(world.read(world.main()), SHARED);
        assert_eq!(world.spy.0.load(Ordering::SeqCst), 0);

        // The same plan on another fork of the same Home names the same run.
        let (_, again) = world
            .fork("again")
            .into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
            .map_err(|(_, denial)| denial)
            .expect("the same plan runs again");
        assert_eq!(again.plan_digest, report.plan_digest);
    });
}

#[test]
fn a_refused_dry_run_returns_its_fork_unchanged_until_its_records_are_repaired() {
    on_each_medium(|world| {
        assert_eq!(
            world.set(world.main(), P0_ONLY, 1),
            RetentionVerdict::Performed(P0_ONLY)
        );
        let (fork, denial) = world
            .fork("repair")
            .into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
            .map(|_| ())
            .expect_err("a record breaks the successor's rule");
        assert!(
            matches!(denial, ForkDenial::MigrationRefused(_)),
            "{denial}"
        );
        let fork = fork.expect("a known refusal preserves the original fork");
        let forked = branch_of(&world, &fork);
        assert_eq!(
            world.set(forked, P0_ONLY + 1, 2),
            RetentionVerdict::Performed(P0_ONLY + 1),
            "the fork still runs the first program"
        );
        let (dry_run, report) = fork
            .into_dry_run::<RetentionProgramP1>(&world.auth(), repairing())
            .map_err(|(_, denial)| denial)
            .expect("the repaired records satisfy the successor");
        assert_eq!(report.records_repaired, 1);
        assert_eq!(world.read(branch_of(&world, &dry_run)), P1_ONLY);
        assert_eq!(
            world.read(world.main()),
            P0_ONLY,
            "the Home is not repaired"
        );
        assert_eq!(world.spy.0.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn a_dry_run_stopped_before_it_published_never_happened() {
    on_each_medium(|world| {
        let fork = world.fork("stopped");
        let auth = world.auth();
        // The process is lost between recording the run and publishing it.
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let plan = Plan::new(64).migrating(|_, _, _| panic!("the process is lost"));
            drop(fork.into_dry_run::<RetentionProgramP1>(&auth, plan));
        }));
        assert!(stopped.is_err());

        let world = world.reopened(false);
        assert!(matches!(
            world.open_dry_run("stopped"),
            Err(ForkDenial::NotDryRun)
        ));
        let fork = world
            .open_fork("stopped")
            .expect("the fork is still promotable");
        let forked = branch_of(&world, &fork);
        assert_eq!(
            world.set(forked, P0_ONLY, 1),
            RetentionVerdict::Performed(P0_ONLY),
            "and still runs the first program"
        );
        assert_eq!(
            world.set(forked, SHARED, 2),
            RetentionVerdict::Performed(SHARED)
        );
        fork.into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
            .map_err(|(_, denial)| denial)
            .expect("the run can be tried again");
        assert_eq!(world.spy.0.load(Ordering::SeqCst), 0);
    });
}

#[test]
fn a_published_dry_run_is_one_after_every_reopening() {
    for closed in [true, false] {
        on_each_medium(|world| {
            let (dry_run, _) = world
                .fork("published")
                .into_dry_run::<RetentionProgramP1>(&world.auth(), Plan::new(64))
                .map_err(|(_, denial)| denial)
                .expect("the dry run happens");
            let domain = dry_run.incarnation_domain();
            drop(dry_run);
            let world = world.reopened(closed);
            assert!(matches!(
                world.open_fork("published"),
                Err(ForkDenial::DryRunOnly)
            ));
            let dry_run = world
                .open_dry_run("published")
                .expect("a dry run reopens as a dry run");
            assert_eq!(dry_run.incarnation_domain(), domain);
            let forked = branch_of(&world, &dry_run);
            assert!(violated(&world.set(forked, P0_ONLY, 1)));
            let source = *world.home.runtime().owned_revision();
            let scope = request_scope();
            let principal =
                authenticate_operator(world.home.primary_graph().installed_schema(), &scope);
            let running = world
                .home
                .branches()
                .programs(world.main(), &principal, &scope)
                .inspect()
                .expect("the Home names its program");
            assert_eq!(running.revision(), &source, "the Home never migrated");
            assert_eq!(world.spy.0.load(Ordering::SeqCst), 0);
        });
    }
}

mod adoption_fence;
mod program_version_merge;
mod reopen_trace;
