//! Who governs the board, who browses it, and what each member reaches: a
//! sprint it staffs, every task such a sprint plans, and every task those
//! wait on through the maintained `Blocks` closure.
use worth_query_decl::facade::application_schema::fragment::{
    column_member, RecordColumnMember, Registration,
};
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::branches::DisclosureScope;
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;

use super::schema::*;

worth_query_ability!(pub GovernBoard scoped_to Member, in BoardSchema);
worth_query_ability!(pub BrowseBoard scoped_to Member, in BoardSchema);
worth_query_ability!(pub WorkOnTask scoped_to Task, in BoardSchema);
worth_query_ability!(pub StaffSprint scoped_to Sprint, in BoardSchema);
worth_query_ability!(pub AwaitTask scoped_to Task, in BoardSchema);
worth_query_policy!(pub GovernancePolicy in BoardSchema);
worth_query_policy!(pub BrowsingPolicy in BoardSchema);
worth_query_policy!(pub TaskPolicy in BoardSchema);
worth_query_policy!(pub SprintPolicy in BoardSchema);
worth_query_policy!(pub AwaitPolicy in BoardSchema);

/// The `Blocks` closure's declared depth.
pub const BLOCKS_DEPTH: u32 = 4;
pub const BLOCKS_CLOSURE: &str = "blocks_closure";

pub const OWNER: u64 = 1;
pub const CONTRACTOR: u64 = 2;

fn member(id: u64) -> ApplicationAuthorizationPathBuilder<BoardSchema, Member, Member> {
    ApplicationAuthorizationPathBuilder::from_principal(Member::reference())
        .where_equal(
            MemberRow::COL.member_id,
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
            .ability(AwaitTask::reference())
            .policy(GovernancePolicy::reference())
            .policy(BrowsingPolicy::reference())
            .policy(TaskPolicy::reference())
            .policy(SprintPolicy::reference())
            .policy(AwaitPolicy::reference())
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
            )
            .ability_policy(
                AwaitTask::reference(),
                AwaitPolicy::reference(),
                [staffed()
                    .forward(Plans::reference())
                    .transitive_forward(Blocks::reference(), blocks_depth())
                    .allow(Task::reference())],
            ))
    }
}

fn blocks_depth() -> ApplicationAuthorizationTransitiveDepth {
    ApplicationAuthorizationTransitiveDepth::new(BLOCKS_DEPTH).expect("a closure depth")
}

pub fn governs() -> WorthQueryEligibilityQuestion<
    BoardSchema,
    Desk,
    GovernBoard,
    <MemberRow as RecordColumnMember<{ column_member("member_id") }>>::Selector,
> {
    WorthQueryEligibilityQuestion::new(
        Desk,
        GovernBoard::reference(),
        MemberRow::COL.member_id,
        OWNER,
    )
}

pub fn browses() -> WorthQueryEligibilityQuestion<
    BoardSchema,
    Desk,
    BrowseBoard,
    <MemberRow as RecordColumnMember<{ column_member("member_id") }>>::Selector,
> {
    WorthQueryEligibilityQuestion::new(
        Desk,
        BrowseBoard::reference(),
        MemberRow::COL.member_id,
        CONTRACTOR,
    )
}

/// What a browsing contractor may be shown: tasks by key and label but not
/// their hours, sprints, memos, and how sprints plan tasks and tasks cite memos.
pub fn board() -> DisclosureScope<BoardSchema> {
    DisclosureScope::new()
        .entity(Task::reference())
        .column(TaskRow::COL.task_id)
        .column(TaskRow::COL.label)
        .entity(Sprint::reference())
        .column(SprintRow::COL.sprint_id)
        .entity(Memo::reference())
        .column(MemoRow::COL.text)
        .relation(Plans::reference())
        .relation(Cites::reference())
}
