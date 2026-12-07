//! Compare the scoped Signal observations of Directory Homes with different hidden facts.
use super::{
    branch_signal_parity::{BranchDag, BranchDagRead},
    program::{self, GovernedAuthorization, AREA, BODY_IDS, BODY_WITHOUT_FACES, OWNERS},
    schema::*,
    Probe,
};
use std::{path::Path, time::Duration};
use worth_query_decl::facade::{
    application_schema::{fragment::Registration, *},
    worth_query_ability, worth_query_policy,
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    branches::{BranchName, BranchReadingDelivery, BranchSignalRoot},
    eligibility::WorthQueryEligibilityQuestion,
    forks::{AuthContext, ForkAuthorization, ForkSpec},
    primary_graph::{
        ObservationPolicy, WorthQueryApplicationEntityKey, WorthQueryApplicationRelationSeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
        WorthQuerySessionReadingDenial,
    },
    WorthQueryReadDenial,
};

worth_query_ability!(pub ReadSignalBody scoped_to Body, in BodySchema);
worth_query_policy!(pub SignalReadingPolicy in BodySchema);
impl OperationRequiresAbility<BranchDagRead> for ReadSignalBody {}

pub struct SignalReadingAccess;
impl Registration<BodySchema> for SignalReadingAccess {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<BodySchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BodySchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(schema
            .ability(ReadSignalBody::reference())
            .policy(SignalReadingPolicy::reference())
            .ability_policy(
                ReadSignalBody::reference(),
                SignalReadingPolicy::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
                        .forward(ReadsBody::reference())
                        .allow(Body::reference()),
                ],
            )
            .operation_requires_ability(BranchDagRead::reference(), ReadSignalBody::reference()))
    }
}

pub(super) fn seed_reading_grants(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BodySchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for (owner, bodies) in [
        (OWNERS[0], BODY_IDS[..2].as_ref()),
        (
            OWNERS[1],
            &[BODY_IDS[0], BODY_IDS[1], BODY_IDS[2], BODY_WITHOUT_FACES],
        ),
    ] {
        for &body in bodies {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                ReadsBody::reference(),
                format!("signal-reader-{owner}-{body}"),
                WorthQueryApplicationEntityKey::new(format!("owner-{owner}")).unwrap(),
                program::body_key(body),
            ))?;
        }
    }
    Ok(())
}

#[test]
fn hidden_rows_and_environment_branches_do_not_change_scoped_signal_observations() {
    let directory = crate::test_directory::TestDirectory::new("signal-disclosure-worlds");
    let visible = observe(&directory.path().join("visible"), false);
    let paired = observe(&directory.path().join("paired"), true);
    assert_eq!(visible, paired);
    assert_eq!(
        visible,
        [AREA, AREA, 0, 200, AREA + 2, AREA + 2].map(u64::to_le_bytes)
    );
}

fn observe(path: &Path, hidden_changes: bool) -> [[u8; 8]; 6] {
    let clock = WorthQueryAdmissionClock::system();
    let probe = Probe::default();
    let config = program::config(&clock, &probe, false).with_fork_authorization(
        ForkAuthorization::forking(WorthQueryEligibilityQuestion::new(
            Desk,
            GovernedAuthorization::reference(),
            OwnerRow::COL.id,
            OWNERS[1],
        )),
    );
    let home = program::BodyHome::open_directory(path, config).unwrap();
    let reader = home
        .local_session(program::local(OWNERS[0]), &clock)
        .unwrap();
    let admin = home
        .local_session(program::local(OWNERS[1]), &clock)
        .unwrap();
    let branches = reader.branches();
    let main = reader.branch();
    let name = BranchName::new("exp").unwrap();
    let at = branches.observe(main).unwrap().revision();
    let draft = branches.create_branch(main, &name, at).unwrap().branch();
    let reader_draft = reader.clone().on_branch(draft);
    let admin_draft = admin.clone().on_branch(draft);
    let root = BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    let hidden_root = BODY_IDS[2];
    let graph = branches.live_graph(&draft).unwrap();
    let (mut watch, initial) = graph
        .observe(ObservationPolicy::meaningful_change())
        .subscribe_reading_with_initial::<BranchDag>(&root)
        .unwrap();
    let fork = hidden_changes.then(|| {
        admin
            .branches()
            .fork_environment(ForkSpec::sandbox("private"))
            .unwrap()
    });
    if let Some(fork) = &fork {
        let scope = admin.fresh_scope();
        let private = fork.session(admin.principal(), &scope).unwrap();
        private
            .run(Edit {
                body: BODY_IDS[0],
                verb: Verb::Resize(42),
            })
            .unwrap();
        assert_eq!(*private.read::<BranchDag>(&root, &()).unwrap(), 26);
        assert!(branches.live_graph(&private.branch()).is_err());
        assert!(branches
            .compare_derived_to_target(&private.branch(), &main, &root)
            .is_err());
        admin_draft
            .run(Edit {
                body: hidden_root,
                verb: Verb::Resize(42),
            })
            .unwrap();
    }
    assert_eq!(
        *admin_draft.read::<BranchDag>(&hidden_root, &()).unwrap(),
        if hidden_changes { 26 } else { AREA }
    );
    assert!(matches!(
        reader_draft.read::<BranchDag>(&hidden_root, &()),
        Err(WorthQueryReadDenial::Reading(
            WorthQuerySessionReadingDenial::Authorization(_)
        ))
    ));
    assert!(watch.next(Duration::ZERO).unwrap().is_none());
    let queried = *reader_draft.read::<BranchDag>(&root, &()).unwrap();
    let compared = branches
        .compare_derived_to_target(&draft, &main, &root)
        .unwrap();
    assert_eq!(*compared.branch_value(), queried);
    reader_draft
        .run(Edit {
            body: BODY_IDS[0],
            verb: Verb::Resize(14),
        })
        .unwrap();
    let Some(BranchReadingDelivery::Value(delivered)) = watch.next(super::PROMPTLY).unwrap() else {
        panic!("the visible edit changes the watch");
    };
    let now = *reader_draft.read::<BranchDag>(&root, &()).unwrap();
    if let Some(fork) = fork {
        let scope = admin.fresh_scope();
        fork.discard(&AuthContext::new(admin.principal().clone(), &scope))
            .map_err(|(_, denial)| denial)
            .unwrap();
    }
    [
        *initial,
        *compared.target_value(),
        compared.recomputed_nodes_on_branch() as u64,
        compared.shared_unchanged_nodes() as u64,
        *delivered,
        now,
    ]
    .map(u64::to_le_bytes)
}
