//! Who governs the board, who browses it, and what each member reaches: a
//! sprint it staffs, and every task such a sprint plans.
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::branches::DisclosureScope;
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;

use super::schema::*;

worth_query_ability!(pub GovernBoard scoped_to Member, in BoardSchema);
worth_query_ability!(pub BrowseBoard scoped_to Member, in BoardSchema);
worth_query_ability!(pub WorkOnTask scoped_to Task, in BoardSchema);
worth_query_ability!(pub StaffSprint scoped_to Sprint, in BoardSchema);
worth_query_policy!(pub GovernancePolicy in BoardSchema);
worth_query_policy!(pub BrowsingPolicy in BoardSchema);
worth_query_policy!(pub TaskPolicy in BoardSchema);
worth_query_policy!(pub SprintPolicy in BoardSchema);

pub const OWNER: u64 = 1;
pub const CONTRACTOR: u64 = 2;

fn member(id: u64) -> ApplicationAuthorizationPathBuilder<BoardSchema, Member, Member> {
    ApplicationAuthorizationPathBuilder::from_principal(Member::reference())
        .where_equal(
            MemberFacts::member_id(),
            ApplicationEncodedScalarValue::try_new(id).expect("a member id encodes"),
        )
        .expect("the member id is an equality column")
}

fn staffed() -> ApplicationAuthorizationPathBuilder<BoardSchema, Sprint, Member> {
    ApplicationAuthorizationPathBuilder::from_principal(Member::reference())
        .forward(Staffs::reference())
}

pub struct BoardAccess;
impl Registration<BoardSchema> for BoardAccess {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<BoardSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BoardSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(builder
            .ability(GovernBoard::reference())
            .ability(BrowseBoard::reference())
            .ability(WorkOnTask::reference())
            .ability(StaffSprint::reference())
            .policy(GovernancePolicy::reference())
            .policy(BrowsingPolicy::reference())
            .policy(TaskPolicy::reference())
            .policy(SprintPolicy::reference())
            .ability_policy(
                GovernBoard::reference(),
                GovernancePolicy::reference(),
                [member(OWNER).allow(Member::reference())],
            )
            .ability_policy(
                BrowseBoard::reference(),
                BrowsingPolicy::reference(),
                [member(CONTRACTOR).allow(Member::reference())],
            )
            .ability_policy(
                WorkOnTask::reference(),
                TaskPolicy::reference(),
                [staffed()
                    .forward(Plans::reference())
                    .allow(Task::reference())],
            )
            .ability_policy(
                StaffSprint::reference(),
                SprintPolicy::reference(),
                [staffed().allow(Sprint::reference())],
            ))
    }
}

pub fn governs() -> WorthQueryEligibilityQuestion<BoardSchema, Desk, GovernBoard, MemberId> {
    WorthQueryEligibilityQuestion::new(
        Desk,
        GovernBoard::reference(),
        MemberFacts::member_id(),
        OWNER,
    )
}

pub fn browses() -> WorthQueryEligibilityQuestion<BoardSchema, Desk, BrowseBoard, MemberId> {
    WorthQueryEligibilityQuestion::new(
        Desk,
        BrowseBoard::reference(),
        MemberFacts::member_id(),
        CONTRACTOR,
    )
}

/// What a browsing contractor may be shown: tasks with both labels but not
/// their hours, sprints, memos, budgets by key, and how they are joined.
pub fn board() -> DisclosureScope<BoardSchema> {
    DisclosureScope::new()
        .entity(Task::reference())
        .column(TaskFacts::task_id())
        .column(TaskFacts::label())
        .column(TaskNotes::label())
        .entity(Sprint::reference())
        .column(SprintFacts::sprint_id())
        .entity(Memo::reference())
        .column(MemoFacts::text())
        .entity(Budget::reference())
        .column(BudgetFacts::budget_id())
        .relation(Plans::reference())
        .relation(Cites::reference())
}
