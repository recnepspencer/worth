//! The court's one principal can cut, read and merge its sketch branches.
use worth_query_decl::facade::{
    application_schema::{fragment::Registration, *},
    worth_query_ability, worth_query_policy,
};
use worth_query_host::facade::{
    branches::BranchAuthorization, eligibility::WorthQueryEligibilityQuestion,
};

use super::schema::{Desktop, Owner, OwnerRow, SketchSchema};

worth_query_ability!(pub GovernSketchBranches scoped_to Owner, in SketchSchema);
worth_query_policy!(pub SketchGovernancePolicy in SketchSchema);

pub struct BranchGovernance;

impl Registration<SketchSchema> for BranchGovernance {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SketchSchema>, ApplicationSchemaDeclarationDenial>
    {
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
            .where_equal(
                OwnerRow::COL.id,
                ApplicationEncodedScalarValue::try_new(1_u64).unwrap(),
            )
            .unwrap();
        Ok(builder
            .policy(SketchGovernancePolicy::reference())
            .ability(GovernSketchBranches::reference())
            .ability_policy(
                GovernSketchBranches::reference(),
                SketchGovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            ))
    }
}

pub(super) fn branch_authorization() -> BranchAuthorization<SketchSchema> {
    let governs = || {
        WorthQueryEligibilityQuestion::new(
            Desktop,
            GovernSketchBranches::reference(),
            OwnerRow::COL.id,
            1_u64,
        )
    };
    BranchAuthorization::reading(governs())
        .creating(governs())
        .merging(governs())
}
