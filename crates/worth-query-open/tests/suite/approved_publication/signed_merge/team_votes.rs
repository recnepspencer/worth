//! Team members vote from sessions acting for their own purposes. A purpose
//! narrows what a voter reads for. It never lends the vote a right.
use super::*;
use worth_query_decl::{PurposeId, Rights};
use worth_query_host::Grant;

const DESIGN: PurposeId = PurposeId::new(1);
const QUALITY: PurposeId = PurposeId::new(2);
const RELEASE: PurposeId = PurposeId::new(3);

impl Release {
    fn for_team_purposes() -> Self {
        let mut r = Self::new();
        r.actor = r.actor.with_purpose(Some(RELEASE));
        r.reviewer = r.reviewer.with_purpose(Some(DESIGN));
        r.second = r.second.with_purpose(Some(QUALITY));
        r
    }
    /// Leaves the reviewer its branch rights on `main`, except `bound`,
    /// which it holds only while acting for `DESIGN`.
    fn bind_reviewer(&self, bound: Ability) {
        let (who, main) = (self.reviewer.principal(), GrantTarget::Branch(MAIN));
        let all = [
            Ability::Enter,
            Ability::Read,
            Ability::ReadSensitive,
            Ability::Approve,
        ];
        let open: Vec<_> = all.into_iter().filter(|right| *right != bound).collect();
        self.home
            .govern(|tx| tx.revoke(main, worth_query_host::grant_named(b"reviewer@main")))
            .unwrap();
        self.home
            .govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(b"reviewer-open"),
                    who,
                    Rights::of(&open),
                    main,
                ))
            })
            .unwrap();
        self.home
            .govern(|tx| {
                tx.grant(
                    &Grant::allow(
                        worth_query_host::grant_named(b"reviewer-bound"),
                        who,
                        Rights::of(&[bound]),
                        main,
                    )
                    .for_purpose(DESIGN),
                )
            })
            .unwrap();
    }
}

#[test]
fn a_quorum_of_differently_purposed_voters_releases_once() {
    let r = Release::for_team_purposes();
    let p = r.signed(1);
    r.reviewer.branches().approve(p.proposal()).unwrap();
    assert!(r
        .actor
        .prepare_signed_merge(&p, Some(&r.sign_proof(&p)), |_| Ok(()))
        .is_err());
    r.second.branches().approve(p.proposal()).unwrap();
    let Status::Published(receipt) = r.actor.publish_signed_merge(r.stage(&p)).unwrap() else {
        panic!("no receipt")
    };
    let info = r
        .actor
        .history()
        .commit_info(receipt.commit)
        .unwrap()
        .unwrap();
    assert_eq!(info.approvers().len(), 2);
    assert_eq!(r.actor.pin().unwrap().commit(), receipt.commit);
}

#[test]
fn disclosure_bound_to_a_purpose_opens_the_vote_only_to_that_purpose() {
    let mut r = Release::for_team_purposes();
    r.bind_reviewer(Ability::ReadSensitive);
    let p = r.signed(1);
    for other in [None, Some(QUALITY)] {
        r.reviewer = r.reviewer.with_purpose(other);
        assert!(r.reviewer.branches().approve(p.proposal()).is_err());
    }
    r.reviewer = r.reviewer.with_purpose(Some(DESIGN));
    r.reviewer.branches().approve(p.proposal()).unwrap();
    r.second.branches().approve(p.proposal()).unwrap();
    assert!(matches!(
        r.actor.publish_signed_merge(r.stage(&p)),
        Ok(Status::Published(_))
    ));
}

#[test]
fn an_approval_right_bound_to_a_purpose_casts_no_vote() {
    let r = Release::for_team_purposes();
    r.bind_reviewer(Ability::Approve);
    let p = r.signed(1);
    assert!(r.reviewer.branches().approve(p.proposal()).is_err());
}

#[test]
fn stale_revoked_and_foreign_votes_refuse_whatever_the_purpose() {
    for cause in 0..3 {
        let r = Release::for_team_purposes();
        let foreign = Release::for_team_purposes();
        let p = r.signed(1);
        let voter = match cause {
            0 => {
                change(&r.writers[0], r.rows[0], 5);
                &r.reviewer
            }
            1 => {
                r.home
                    .govern(|tx| {
                        tx.revoke(
                            GrantTarget::Branch(MAIN),
                            worth_query_host::grant_named(b"reviewer@main"),
                        )
                    })
                    .unwrap();
                &r.reviewer
            }
            _ => {
                change(&foreign.writers[0], foreign.rows[0], 5);
                &foreign.reviewer
            }
        };
        assert!(voter.branches().approve(p.proposal()).is_err(), "{cause}");
    }
}

#[test]
fn a_vote_revoked_after_it_was_cast_no_longer_counts() {
    let r = Release::for_team_purposes();
    let p = r.voted();
    r.home
        .govern(|tx| {
            tx.revoke(
                GrantTarget::Branch(MAIN),
                worth_query_host::grant_named(b"second@main"),
            )
        })
        .unwrap();
    assert!(r
        .actor
        .prepare_signed_merge(&p, Some(&r.sign_proof(&p)), |_| Ok(()))
        .is_err());
}
