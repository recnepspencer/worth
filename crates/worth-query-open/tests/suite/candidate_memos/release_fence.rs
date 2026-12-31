//! What a merge candidate disclosed is handed over while the heads and the
//! authority that decided it stand. Writing a memo, or committing to a
//! branch the merge never read, moves neither. Everything else refuses,
//! and the refusal leaves the home as the concurrent change left it.

use crate::suite::one_job::{AskOnce, SaveOnce};
use worth_query_decl::lowering::RefOrigin;
use worth_query_decl::{Ability, BranchProtection, ScopeKey};
use worth_query_host::{
    BranchId, CommitId, Error, GrantTarget, Home, PinnedSnapshot, Session, SnapshotRead, MAIN,
};

use super::super::fixture::{grant, text, Cad, CadOp, Count, GovUnit, PartCount, OWNER, VIEWER};
use super::{edit, workspace, Id, Ran};

struct World {
    home: Home<Cad>,
    merger: Session<Cad>,
    source: BranchId,
    /// A branch the merge never reads.
    other: BranchId,
    parts: Vec<Id>,
    ran: Ran,
}

/// Every fact a partial publication could have moved.
type Facts = (
    [CommitId; 3],
    Vec<(String, BranchId)>,
    BranchProtection,
    u64,
);

type Meanwhile = fn(&World);

impl World {
    fn new() -> Self {
        let (home, merger, source, ran) = workspace();
        let parts = ran.parts.clone();
        edit(
            &merger,
            source,
            vec![CadOp::SetPartX {
                part: parts[0],
                x: 90,
            }],
        );
        let other = merger.branches().create("other").unwrap();
        for (label, target) in [("publish", MAIN), ("freeze", source)] {
            let target = GrantTarget::Branch(target);
            let who = merger.principal();
            grant(&home, (label, who), &[Ability::Protect], target);
        }
        let world = Self {
            home,
            merger,
            source,
            other,
            parts,
            ran,
        };
        world.persist(&world.merger.pin().unwrap(), 1);
        world
    }

    fn persist(&self, pin: &PinnedSnapshot<Cad>, i: usize) -> u64 {
        let x = Count::X(self.parts[i]);
        self.home.save::<PartCount>(pin, x).unwrap()
    }

    fn facts(&self) -> Facts {
        let session = self.home.session(self.merger.principal()).unwrap();
        let branches = session.branches();
        let heads = [MAIN, self.source, self.other].map(|branch| {
            branches.switch(branch).unwrap();
            session.pin().unwrap().commit()
        });
        (
            heads,
            branches.list("").unwrap(),
            worth_query_ops::OpsHome::new(&self.home)
                .governance()
                .protection(self.source)
                .unwrap(),
            worth_query_ops::OpsHome::new(&self.home)
                .media_counters()
                .writes,
        )
    }

    /// Inspects the candidate while `meanwhile` changes the home, and
    /// answers with the facts as `meanwhile` left them. Reads part 1
    /// through its memo when `recalls`, else the row the merge changes.
    fn inspect(&self, recalls: bool, meanwhile: Meanwhile) -> (Result<u64, Error>, Facts) {
        let branches = self.merger.branches();
        let review = branches
            .review(worth_query_host::ReviewTarget::Merge(self.source))
            .unwrap();
        let mut left = None;
        let answer = review.with_candidate(|candidate| {
            let read = if recalls {
                self.ran.take();
                let x = candidate.once::<PartCount>(Count::X(self.parts[1]))?;
                assert!(self.ran.take().is_empty(), "its memo stands");
                x
            } else {
                candidate.view(self.parts[0])?.x as u64
            };
            meanwhile(self);
            left = Some(self.facts());
            Ok(read)
        });
        (answer, left.unwrap())
    }
}

#[test]
fn a_memo_or_an_unrelated_branch_written_during_a_preview_voids_nothing() {
    let quiet: [(&str, Meanwhile); 2] = [
        ("memo", |w| {
            let writes = worth_query_ops::OpsHome::new(&w.home)
                .media_counters()
                .writes;
            assert_eq!(w.persist(&w.merger.pin().unwrap(), 4), 4);
            assert!(
                worth_query_ops::OpsHome::new(&w.home)
                    .media_counters()
                    .writes
                    > writes
            );
        }),
        ("unrelated branch", |w| {
            edit(
                &w.merger,
                w.other,
                vec![CadOp::SetPartY {
                    part: w.parts[0],
                    y: 3,
                }],
            );
        }),
    ];
    for (name, meanwhile) in quiet {
        for (recalls, value) in [(false, 90), (true, 1)] {
            let world = World::new();
            let (answer, left) = world.inspect(recalls, meanwhile);
            assert_eq!(answer.unwrap(), value, "{name}");
            assert_eq!(world.facts(), left, "{name}");
            let branches = world.merger.branches();
            branches.merge_branch(world.source, None, None).unwrap();
            let landed = world.merger.pin().unwrap();
            assert_eq!(landed.view(world.parts[0]).unwrap().x, 90, "{name}");
        }
    }
}

fn refuses(moves: &[(&str, Meanwhile)]) {
    for &(name, meanwhile) in moves {
        for recalls in [false, true] {
            let world = World::new();
            let (answer, left) = world.inspect(recalls, meanwhile);
            assert!(
                matches!(answer, Err(ref e) if e.code() == "HOST_RELEASE_UNAVAILABLE"),
                "{name}: {answer:?}"
            );
            assert_eq!(world.facts(), left, "{name}: the refusal wrote nothing");
        }
    }
}

#[test]
fn a_moved_target_or_source_head_refuses_the_candidate() {
    refuses(&[
        ("target", |w| {
            edit(
                &w.merger,
                MAIN,
                vec![CadOp::SetPartY {
                    part: w.parts[5],
                    y: 1,
                }],
            );
        }),
        ("source", |w| {
            edit(
                &w.merger,
                w.source,
                vec![CadOp::SetPartY {
                    part: w.parts[5],
                    y: 1,
                }],
            );
        }),
        ("target, there and back", |w| {
            edit(
                &w.merger,
                MAIN,
                vec![CadOp::SetPartY {
                    part: w.parts[5],
                    y: 1,
                }],
            );
            w.merger
                .history()
                .undo(&w.merger.branch_head().unwrap())
                .unwrap();
        }),
    ]);
}

#[test]
fn moved_authority_membership_or_protection_refuses_the_candidate() {
    refuses(&[
        ("registration", |w| {
            w.home
                .govern(|tx| tx.set_principal(b"auditor", true))
                .unwrap();
        }),
        ("scope grant", |w| {
            let who = w.merger.principal();
            let scope = GrantTarget::Scope(ScopeKey::__from_raw_storage(9));
            grant(&w.home, ("elsewhere", who), VIEWER, scope);
        }),
        // To another principal: the merger's own posture never moves.
        ("target branch grant", |w| {
            let editor = worth_query_ops::OpsHome::new(&w.home)
                .governance()
                .find_principal(b"editor")
                .unwrap()
                .0;
            grant(&w.home, ("more", editor), OWNER, GrantTarget::Branch(MAIN));
        }),
        ("source branch grant", |w| {
            let editor = worth_query_ops::OpsHome::new(&w.home)
                .governance()
                .find_principal(b"editor")
                .unwrap()
                .0;
            let source = GrantTarget::Branch(w.source);
            grant(&w.home, ("more", editor), OWNER, source);
        }),
        ("target branch revocation", |w| {
            let id = worth_query_host::grant_named(b"publish");
            w.home
                .govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), id))
                .unwrap();
        }),
        ("membership", |w| {
            let governance = worth_query_ops::OpsHome::new(&w.home).governance();
            let editor = governance.find_principal(b"editor").unwrap().0;
            w.home
                .govern(|tx| tx.set_member(editor, w.merger.principal(), true))
                .unwrap();
        }),
        ("protection", |w| {
            let frozen = BranchProtection::open().forbid_direct_writes();
            worth_query_ops::OpsHome::new(&w.home)
                .governance()
                .protect(w.source, frozen)
                .unwrap();
        }),
    ]);
}

#[test]
fn a_moved_record_a_publication_may_rest_on_refuses_the_candidate() {
    refuses(&[
        ("record of the target", |w| {
            edit(
                &w.merger,
                MAIN,
                vec![CadOp::SetPartCost {
                    part: w.parts[2],
                    cost: 1,
                }],
            );
        }),
        ("record every branch shares", |w| {
            let head = w.merger.pin().unwrap().commit();
            let unit = |per_metre| GovUnit {
                code: text("mm"),
                per_metre,
                supplier: None,
            };
            w.home
                .govern(|g| g.put_record(unit(1000)))
                .map(|(answer, _)| answer)
                .unwrap();
            assert_eq!(w.merger.pin().unwrap().commit(), head);
        }),
    ]);
}

#[test]
fn a_landing_resting_on_a_record_moved_since_its_preview_publishes_nothing() {
    let world = World::new();
    let waiver = world.parts[2];
    let stamp = || world.merger.pin().unwrap().stamp(waiver).unwrap();
    let land = |stamp| {
        let refs = world.merger.branches().ref_transaction()?;
        refs.pin("snapshot/reviewed", RefOrigin::LandedCommit)
            .protect(
                world.source,
                BranchProtection::open().forbid_direct_writes(),
            )
            .expect_stamp(waiver, stamp)
            .merge(world.source, None, None)
    };
    let checked = stamp();
    let (answer, _) = world.inspect(true, |w| {
        w.persist(&w.merger.pin().unwrap(), 4);
    });
    assert_eq!(answer.unwrap(), 1);
    edit(
        &world.merger,
        MAIN,
        vec![CadOp::SetPartX { part: waiver, x: 7 }],
    );
    let before = world.facts();
    let refused = land(checked).unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_inner(&refused), worth_query_runtime::ErrorInner::Relational(e)
            if **e == worth_relational::Error::ExpectationFailed { entity: waiver.id() }),
        "{refused:?}"
    );
    assert_eq!(world.facts(), before);
    land(stamp()).unwrap();
    let landed = world.merger.pin().unwrap();
    assert_eq!(landed.view(world.parts[0]).unwrap().x, 90);
}
