//! Branch settlement refuses a family whose recut depends on prior outputs.
use std::path::PathBuf;

use worth_query_decl::facade::application_schema::{fragment::Registration, *};
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::branches::{
    BranchAuthorization, BranchDenial, BranchName, CherryPickOptions, CherryPickParent,
    MergeDenial, MergeOutcome, PreviewOutcome, RefSpec,
};
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

use super::courts::{cut, PANEL};
use super::panel::Resize;
use super::schema::{Desktop, Owner, OwnerRow};
use super::{PanelProgram, PanelSchema, Workshop};

worth_query_ability!(pub GovernBranches scoped_to Owner, in PanelSchema);
worth_query_policy!(pub GovernancePolicy in PanelSchema);

/// The owner governs the branches.
pub struct Governance;
impl Registration<PanelSchema> for Governance {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<PanelSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<PanelSchema>, ApplicationSchemaDeclarationDenial>
    {
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference());
        Ok(builder
            .policy(GovernancePolicy::reference())
            .ability(GovernBranches::reference())
            .ability_policy(
                GovernBranches::reference(),
                GovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            ))
    }
}

impl worth_query_host::InstallableProgram for PanelProgram {
    type Schema = PanelSchema;

    fn branch_authorization() -> Option<BranchAuthorization<PanelSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerRow::COL.id,
                1,
            )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs())
                .deleting(governs()),
        )
    }
    fn fork_authorization(
    ) -> Option<worth_query_host::facade::forks::ForkAuthorization<PanelSchema>> {
        Some(worth_query_host::facade::forks::ForkAuthorization::forking(
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerRow::COL.id,
                1,
            ),
        ))
    }
}

#[test]
fn a_branch_merges_authored_edits_and_refuses_a_history_dependent_recut() {
    let memory = Workshop::open();
    create_history_dependent_recut(&memory);
    refuse_history_dependent_recut(&memory);

    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("history-dependent-recut-{}", std::process::id()));
    let clock = WorthQueryAdmissionClock::system();
    let open = || Workshop {
        home: super::program::open(Some(&path), &clock),
        clock: clock.clone(),
    };
    let directory = open();
    create_history_dependent_recut(&directory);
    refuse_history_dependent_recut(&directory);
    close(directory);
    let reopened = open();
    refuse_history_dependent_recut(&reopened);
    close(reopened);
    std::fs::remove_dir_all(path).unwrap();
}

fn close(workshop: Workshop) {
    workshop
        .home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .expect("the workshop closes")
        .reclaim();
}

fn create_history_dependent_recut(workshop: &Workshop) {
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    let revision = |of| branches.observe(of).unwrap().revision();
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), revision(main))
        .unwrap()
        .branch();

    let resize = Resize {
        panel: PANEL,
        width: 5,
    };
    session.run(resize).expect("the owner resizes the panel");
    let review = |into, from| match branches.preview_merge(into, from) {
        Ok(PreviewOutcome::Preview(preview)) => *preview.review().unwrap(),
        other => panic!("the preview decides: {other:?}"),
    };
    let merged = branches.merge(side, main, &review(side, main));
    assert!(
        matches!(merged, Ok(MergeOutcome::Merged { .. })),
        "{merged:?}"
    );
    let resize = Resize {
        panel: PANEL,
        width: 6,
    };
    session.run(resize).expect("the owner resizes the panel");
    let before = review(side, main);

    assert_eq!(cut(workshop), 1, "the sheet is derived on main alone");
    session
        .run(Resize {
            panel: PANEL,
            width: 7,
        })
        .unwrap();
    assert_eq!(cut(workshop), 1, "the recut reads the original sheet");
    let stale = branches.merge(side, main, &before);
    assert!(matches!(stale, Err(BranchDenial::SourceMoved)), "{stale:?}");
}

fn refuse_history_dependent_recut(workshop: &Workshop) {
    let session = workshop.session();
    let branches = session.branches();
    let main = session.branch();
    let main_head = RefSpec::Head(main);
    let side = branches
        .resolve_ref(&RefSpec::Branch(BranchName::new("side").unwrap()))
        .unwrap()
        .branch();
    let revision = |of| branches.observe(of).unwrap().revision();
    let (at_main, at_side) = (revision(main), revision(side));
    let refused = |answer: Result<(), BranchDenial>| {
        assert!(
            matches!(
                answer,
                Err(BranchDenial::Merge(
                    MergeDenial::DerivedOutputDependsOnHistory { ref family }
                )) if family == "panel-sheet"
            ),
            "{answer:?}"
        );
    };
    refused(branches.preview_merge(side, main).map(drop));
    refused(branches.preview_merge(main, side).map(drop));
    refused(
        branches
            .cherry_pick(
                side,
                at_side,
                &main_head,
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
            .map(drop),
    );
    refused(
        branches
            .revert_commit(main, at_main, &main_head, CherryPickParent::Single)
            .map(drop),
    );
    assert_eq!((revision(main), revision(side)), (at_main, at_side));
}
