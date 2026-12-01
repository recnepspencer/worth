//! What a producer derived on a branch is recomputed, so it is never merged.
use worth_query_decl::facade::application_schema::{fragment::Registration, *};
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::branches::{
    BranchAuthorization, BranchDenial, BranchName, MergeDenial, MergeOutcome, PreviewOutcome,
};
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;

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
                .merging(governs()),
        )
    }
}

#[test]
fn a_branch_merges_what_was_authored_and_refuses_what_was_derived_either_way() {
    let workshop = Workshop::open();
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

    assert_eq!(cut(&workshop), 1, "the sheet is derived on main alone");
    let (at_main, at_side) = (revision(main), revision(side));
    let refused = |answer: Result<(), BranchDenial>| {
        assert!(
            matches!(
                answer,
                Err(BranchDenial::Merge(
                    MergeDenial::DerivedOutputMergeNotYetAdmitted
                ))
            ),
            "{answer:?}"
        );
    };
    refused(branches.preview_merge(side, main).map(drop));
    refused(branches.preview_merge(main, side).map(drop));
    // What was reviewed before it was derived is past, and nothing else can be.
    let stale = branches.merge(side, main, &before);
    assert!(matches!(stale, Err(BranchDenial::SourceMoved)), "{stale:?}");
    assert_eq!((revision(main), revision(side)), (at_main, at_side));
}
