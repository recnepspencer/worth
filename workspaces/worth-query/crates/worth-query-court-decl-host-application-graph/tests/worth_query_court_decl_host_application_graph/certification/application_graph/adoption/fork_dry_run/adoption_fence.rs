use super::*;

#[test]
fn home_programs_cannot_adopt_directly_on_a_fork() {
    use worth_query_host::facade::application_entry::WorthQueryApplicationProgramAdoptionPreparationDenial;
    on_each_medium(|world| {
        let fork = world.fork("governed");
        let branch = branch_of(&world, &fork);
        let auth = world.auth();
        let scope = request_scope();
        let principal =
            authenticate_operator(world.home.primary_graph().installed_schema(), &scope);
        let target = world
            .home
            .runtime()
            .rostered_view::<RetentionProgramP1>()
            .unwrap();
        let programs = world.home.branches().programs(branch, &principal, &scope);
        let requirements = programs.compare(target.owned_revision()).unwrap();
        assert!(matches!(
            programs.adopt(&requirements),
            Err(WorthQueryApplicationProgramAdoptionPreparationDenial::DryRunRequired)
        ));
        let advanced = world
            .home
            .primary_graph()
            .request(&principal, &scope)
            .on_branch(branch)
            .programs();
        let prepare = advanced.adopt(&requirements).unwrap().prepare(64);
        use worth_query_host::facade::primary_graph::{
            WorthQueryBranchAdoptionPreparationDenial, WorthQueryProgramAdoptionAuthorizationDenial,
        };
        assert!(matches!(
            prepare,
            Err(
                WorthQueryApplicationProgramAdoptionPreparationDenial::Adoption(
                    WorthQueryBranchAdoptionPreparationDenial::Authorization(
                        WorthQueryProgramAdoptionAuthorizationDenial::DryRunRequired,
                    ),
                )
            ),
        ));
        let stale = world.open_fork("governed").unwrap();
        let _dry_run = fork
            .into_dry_run::<RetentionProgramP1>(&auth, Plan::new(64))
            .map_err(|(_, denial)| denial)
            .unwrap();
        assert!(matches!(
            stale.into_dry_run::<RetentionProgramP1>(&auth, Plan::new(64)),
            Err((None, ForkDenial::MigrationUnsettled))
        ));
    });
}
