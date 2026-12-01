//! S19 `RebacGrantStale`: an approval whose authorizing grant the other side
//! revoked is never landed silently, either way round.
use super::*;
use document::workflow::{WorkflowGrantStatusInput, WorkflowGrantStatusIntent};
use worth_query_host::facade::branches::{MergeSide, WorkflowEvidenceCause};
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

/// The grant every reviewed-document approval of this program is authorized by.
const APPROVAL_GRANT: &str = "workflow-approval-grant";

impl Lane {
    /// The grant's owner revokes it on `branch`.
    fn revoke_grant(&self, branch: Branch, key: u64) {
        let outcome = self.on(branch, |session| {
            let scope = session.fresh_scope();
            session
                .request(&scope)
                .on_branch(branch)
                .advanced()
                .mutate(WorkflowGrantStatusIntent {
                    input: WorkflowGrantStatusInput {
                        grant_identity: APPROVAL_GRANT.to_owned(),
                        status: "revoked".to_owned(),
                    },
                })
                .without_source()
                .idempotency(&key)
                .execute_in_program(
                    self.home.runtime(),
                    ExecutionAllocationPolicy::SystemAllocation,
                )
                .unwrap()
        });
        assert!(
            matches!(
                outcome,
                WorthQueryApplicationMutationOutcome::Committed { .. }
            ),
            "the grant is revoked: {outcome:?}"
        );
    }
}

/// The approval conflicts as one whose grant fell, held on `held_on`.
fn grant_stale(lane: &Lane, (into, from): (Branch, Branch), held_on: MergeSide) {
    let conflict = lane.conflict(into, from);
    assert_eq!(
        conflict.kind(),
        ConflictKind::RebacGrantStale,
        "{conflict:?}"
    );
    let Some(ConflictValues::WorkflowEvidence(values)) = conflict.values() else {
        panic!("the conflict says which evidence fell: {conflict:?}");
    };
    let cause = WorkflowEvidenceCause::GrantChanged;
    assert_eq!((values.held_on, values.cause), (held_on, cause));
}

#[test]
fn an_approval_whose_grant_the_other_side_revoked_conflicts_as_a_stale_grant() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 5900);
        lane.merged(lane.main(), eco);
        lane.approve(&enrolled, 5910);
        lane.revoke_grant(lane.main(), 5990);
        grant_stale(&lane, (lane.main(), eco), MergeSide::Source);
        grant_stale(&lane, (eco, lane.main()), MergeSide::Target);

        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        grant_stale(&lane, (lane.main(), eco), MergeSide::Source);
        lane.close();
    });
}
