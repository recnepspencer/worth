use std::num::NonZeroUsize;

use worth_query_decl::facade::application_schema::{
    ApplicationBindingContext, U64ApplicationValueBinding,
};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    eligibility::WorthQueryEligibilityQuestion,
    forks::{AuthContext, ForkAuthorization, ForkSpec},
    WorthQueryHomeConfig, DEFAULT_HOST_EXECUTION_WORK_CEILING,
};
use worth_query_host::InstallableProgram;
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::authenticate_operator;

use super::super::{access::ReadBoardRows, queries::TodayIntent, seed};
use super::*;

impl InstallableProgram for Program {
    type Schema = Schema;
}

struct BoardSessionContext;

impl ApplicationBindingContext<Schema> for BoardSessionContext {
    type PrincipalBinding = PrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type IdempotencyKey = u64;
    type DenialBinding = MutateDenial;
    const IDEMPOTENCY_IDENTITY: &'static str = "live-whole-result.mutate.key.v1";

    fn principal_binding(
    ) -> worth_query_decl::facade::application_schema::ApplicationPrincipalBindingRef<
        Schema,
        PrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        PrincipalBinding::reference()
    }
}

#[test]
fn session_work_policy_in_memory() {
    session_work_policy(None);
}

#[test]
fn session_work_policy_in_directory() {
    session_work_policy(Some(
        std::env::temp_dir().join(format!("worth-session-policy-{}", std::process::id())),
    ));
}

fn session_work_policy(directory: Option<PathBuf>) {
    const CONFIGURED: u64 = 1 << 34;
    let default = DEFAULT_HOST_EXECUTION_WORK_CEILING;
    let mut observed = Vec::new();
    for ceiling in [default, CONFIGURED] {
        let scope = request_scope();
        let fork = WorthQueryEligibilityQuestion::new(
            BoardSessionContext,
            ReadBoardRows::reference(),
            select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"),
            "p1".to_owned(),
        );
        let config = WorthQueryHomeConfig::desktop_default(
            ApplicationBuildIdentity::parse(BUILD_ID).unwrap(),
        )
        .with_clock(scope.clock().clone())
        .with_fork_authorization(ForkAuthorization::forking(fork))
        .with_initial_state(|_, graph, schema| {
            seed_board(
                graph,
                schema,
                &[seed(1, "p1", "open", Some(TODAY_CUTOFF_DAYS))],
                &[],
            )
        });
        let config = if ceiling == default {
            config
        } else {
            config.with_execution_policy(policy(ceiling))
        };
        let path = directory
            .as_ref()
            .map(|path| path.with_extension(ceiling.to_string()));
        let home = match &path {
            Some(path) => Home::open_directory(path.clone(), config),
            None => Home::open_memory(config),
        }
        .expect("Home opens with its configured policy");
        let principal = authenticate_operator(home.runtime().installed_schema(), &scope);
        let main = home.session(principal.clone());
        let fork = main
            .branches()
            .fork_environment(ForkSpec::sandbox("session-budget"))
            .unwrap();
        let sandbox = fork.session(&principal, &scope).unwrap();
        observed.push([
            main.policy().work_ceiling(),
            sandbox.policy().work_ceiling(),
        ]);

        let intent = || TodayIntent {
            project: "p1".into(),
            cutoff_days: TODAY_CUTOFF_DAYS,
        };
        let lower = main.clone().with_policy(policy(1 << 31));
        assert_eq!(lower.policy().work_ceiling(), Some(1 << 31));
        assert_eq!(lower.query(intent()).unwrap()[0].key, 1);
        assert!(main.clone().with_policy(policy(1)).query(intent()).is_err());
        assert!(matches!(
            main.with_policy(policy(ceiling + 1)).query(intent()),
            Err(WorthQueryApplicationRequestQueryDenial::ExecutionRequest(
                WorthQueryAdvancementDenial::Resource(
                    WorthQueryManagedComputationResourceDenial::WorkLimit
                )
            ))
        ));

        drop(sandbox);
        fork.discard(&AuthContext::new(principal, &scope))
            .unwrap_or_else(|(_, denial)| panic!("discard fork: {denial:?}"));
        drop(lower);
        close_directory_home(home);
        if let Some(path) = path {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
    assert_eq!(observed, [[Some(default); 2], [Some(CONFIGURED); 2]]);
}

fn policy(ceiling: u64) -> ExecutionRequestPolicy {
    ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, None, Some(ceiling)),
    )
}
