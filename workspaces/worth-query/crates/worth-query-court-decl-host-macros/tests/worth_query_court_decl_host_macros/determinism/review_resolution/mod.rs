//! Seeded public MergeSession runs. The trace records calls and observations.
mod journeys;
mod observations;

use worth_dst::Seed;
use worth_query_host::facade::branches::{
    BranchDenial, BranchProtection, BranchProtectionDenial, LifecycleResolution, MergeConflict,
    MergeDenial, MergeProposal, MergeSession, Open, ProductRevision, RelationResolution,
    ResumedReview, ReviewDigest,
};

use crate::branch_merge_dx::reviewing::{conflicted, head, key, propose};
use crate::branch_merge_dx::{disclosure_court, schema::*, Stockroom};
use observations::{Graph, Row, Trace};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

#[derive(Debug, Clone, Copy)]
enum Resolution {
    Cycle,
    Orphan,
    Cascade,
    Restore,
}

struct Scenario {
    resolution: Resolution,
    titles: [String; 2],
    payload: u64,
    keep_source_value: bool,
    tamper_first: bool,
}

impl Scenario {
    fn seeded(seed: u64, resolution: Resolution) -> Self {
        let mut rng = Seed::new(seed).rng();
        Self {
            resolution,
            titles: [format!("target {seed}"), format!("source {seed}")],
            payload: rng.next_u64() % 10_000 + 1,
            keep_source_value: rng.pick(&[false, true]),
            tamper_first: rng.pick(&[false, true]),
        }
    }

    fn diverge(&self, room: &Stockroom) -> Branch {
        let main = room.main();
        let mut next_key = 0;
        let mut edit = |branch, sku, action| {
            next_key += 1;
            room.edit_with_key(branch, sku, action, next_key);
        };
        edit(
            main,
            "washer",
            Edit::Stock {
                title: "washer".into(),
                on_hand: 10,
            },
        );
        edit(main, "washer", Edit::AddComponent("wing".into()));
        edit(main, "bolt", Edit::DependOn("nut".into(), self.payload));
        let source = room.cut(main, "source");
        edit(main, "washer", Edit::Discard);
        edit(
            main,
            "bolt",
            Edit::ChangeDependency("nut".into(), self.payload + 1),
        );
        edit(source, "bolt", Edit::RemoveDependency("nut".into()));
        edit(
            source,
            "nut",
            Edit::DependOn("bolt".into(), self.payload + 2),
        );
        edit(
            source,
            "washer",
            Edit::RetitleComponent("wing".into(), self.titles[1].clone()),
        );
        edit(main, "bolt", Edit::Retitle(self.titles[0].clone()));
        edit(source, "bolt", Edit::Retitle(self.titles[1].clone()));
        let peer = room.cut(source, "peer");
        // Counsel sees nut, but not the component or its ownership edge.
        edit(peer, "nut", Edit::AddComponent("withheld".into()));
        source
    }

    fn resolve_next(
        &self,
        room: &Stockroom,
        draft: &mut MergeSession<StockSchema, Open>,
        actor: Resolver,
    ) -> Row {
        let resolver = room.session_of(actor.subject());
        let conflict = draft
            .next_unresolved(&resolver)
            .unwrap()
            .expect("an unresolved conflict");
        let prior = draft.session_revision();
        let (kind, choice, result) = match conflict {
            MergeConflict::Value(_) => {
                let choice = if self.keep_source_value {
                    conflict.take_source()
                } else {
                    conflict.take_target()
                };
                (
                    0,
                    u8::from(self.keep_source_value),
                    draft.resolve_field(&resolver, choice.unwrap()),
                )
            }
            MergeConflict::Relation(conflict) => {
                let (code, choice) = match self.resolution {
                    Resolution::Cycle => (0, RelationResolution::KeepTarget),
                    Resolution::Orphan | Resolution::Cascade | Resolution::Restore => {
                        (1, RelationResolution::KeepSource)
                    }
                };
                (1, code, draft.resolve_relation(&resolver, conflict, choice))
            }
            MergeConflict::Lifecycle(conflict) => {
                let (code, choice) = match self.resolution {
                    Resolution::Cycle | Resolution::Cascade => {
                        (0, LifecycleResolution::AcceptDelete)
                    }
                    Resolution::Orphan => (1, LifecycleResolution::KeepModifiedAndRestore),
                    Resolution::Restore => {
                        (2, LifecycleResolution::KeepModifiedAndRestoreAncestors)
                    }
                };
                (
                    2,
                    code,
                    draft.resolve_lifecycle(&resolver, conflict, choice),
                )
            }
            MergeConflict::Naming(_) => panic!("the stockroom declares no naming conflicts"),
        };
        result.unwrap();
        Row {
            actor: actor as u8,
            kind,
            choice,
            revision: draft.session_revision() - prior,
            ..Row::new("Resolve", "Recorded")
        }
    }

    fn run(&self, room: Stockroom, directory: bool) -> Trace {
        let main = room.main();
        let source = self.diverge(&room);
        room.session()
            .branches()
            .set_protection(
                main,
                BranchProtection::protected().require_distinct_approver(),
            )
            .unwrap();

        let at = head(&room, main);
        let mut draft = conflicted(propose(&room, main, source, "seeded graph review"));
        let initial = Graph::read(&room, &self.titles);
        assert_eq!(
            initial.live,
            [0, 1],
            "the parent deletion cascaded on target"
        );
        let mut trace = Trace::new(initial, head(&room, main) != at);
        trace.push(observations::scoped_preview(&room).at_target(&room, at));
        let agent = room.session();
        let (returned, denial) = match draft.seal(&agent) {
            Err(refused) => refused,
            Ok(_) => panic!("seal accepted unresolved conflicts"),
        };
        assert!(
            matches!(denial, BranchDenial::ConflictsRemain),
            "{denial:?}"
        );
        trace.push(Row::seal_refusal(&room, at, denial));
        draft = returned;
        for _ in 0..2 {
            trace.push(
                self.resolve_next(&room, &mut draft, Resolver::Reviewer)
                    .at_target(&room, at),
            );
        }

        let (room, mut draft, resumed) = resume_mid_resolution(room, draft, directory);
        trace.push(resumed.at_target(&room, at));
        trace.push(
            self.resolve_next(&room, &mut draft, Resolver::Owner)
                .at_target(&room, at),
        );
        self.seal(&room, draft, at, &mut trace);
        trace
    }

    fn seal(
        &self,
        room: &Stockroom,
        mut draft: MergeSession<StockSchema, Open>,
        at: ProductRevision,
        trace: &mut Trace,
    ) {
        let agent = room.session();
        assert!(draft.next_unresolved(&agent).unwrap().is_none());
        match draft.seal(&agent) {
            Err((_, denial)) => {
                match self.resolution {
                    Resolution::Cycle => assert!(
                        matches!(denial, BranchDenial::AcyclicityViolation),
                        "{denial:?}"
                    ),
                    Resolution::Orphan => assert!(
                        matches!(denial, BranchDenial::Merge(MergeDenial::OwnedParentMissing)),
                        "{denial:?}"
                    ),
                    valid => panic!("{valid:?} should seal: {denial:?}"),
                }
                trace.push(Row::seal_refusal(room, at, denial));
            }
            Ok(sealed) => {
                assert!(matches!(
                    self.resolution,
                    Resolution::Cascade | Resolution::Restore
                ));
                trace.push(Row::new("Seal", "Sealed").at_target(room, at));
                let proposal = sealed
                    .submit_proposal(&agent)
                    .map_err(|(_, denial)| denial)
                    .unwrap();
                self.approve(room, &proposal, at, trace);
            }
        }
    }

    fn approve(
        &self,
        room: &Stockroom,
        proposal: &MergeProposal<StockSchema>,
        at: ProductRevision,
        trace: &mut Trace,
    ) {
        let main = room.main();
        let packet = room
            .session()
            .branches()
            .review_packet(proposal.id())
            .unwrap();
        trace.push(Row::packet(room, at, &packet));
        let digest = packet.digest();
        let mut bytes = digest.bytes();
        bytes[self.payload as usize % bytes.len()] ^= 1;
        let tampered = ReviewDigest::from_bytes(bytes);
        let mut refused = [(1, "reviewer", digest), (2, "approver", tampered)];
        if self.tamper_first {
            refused.reverse();
        }
        for (actor, subject, presented) in refused {
            trace.push(refused_approval(
                room,
                (proposal, at),
                (actor, subject, presented),
                digest,
            ));
        }
        let approved = room
            .session_of("approver")
            .branches()
            .approve_merge(main, proposal, digest, at, key("distinct approval"))
            .unwrap();
        assert_eq!(approved.settled_revision(), head(room, main));
        assert_ne!(head(room, main), at);
        let published = Graph::read(room, &self.titles);
        assert_eq!(published.value, u8::from(self.keep_source_value));
        assert_eq!(published.edges, [[1, 0]]);
        if matches!(self.resolution, Resolution::Restore) {
            assert_eq!(published.live, [0, 1, 2, 3]);
            assert_eq!(published.owned, [[3, 2]]);
        } else {
            assert_eq!(published.live, [0, 1]);
            assert!(published.owned.is_empty());
        }
        trace.push(Row {
            images: vec![published],
            ..Row::approval(2, digest == packet.digest(), "Settled").at_target(room, at)
        });
    }
}

// The reviewer participates only before reopen. Resolving again after reopen
// would give the Home a second chance to record the reviewer.
#[derive(Clone, Copy)]
#[repr(u8)]
enum Resolver {
    Owner = 0,
    Reviewer = 1,
}

impl Resolver {
    fn subject(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Reviewer => "reviewer",
        }
    }
}

fn resume_mid_resolution(
    room: Stockroom,
    draft: MergeSession<StockSchema, Open>,
    directory: bool,
) -> (Stockroom, MergeSession<StockSchema, Open>, Row) {
    let revision = draft.session_revision();
    let id = draft.id();
    drop(draft);
    let action = if directory { "Reopen" } else { "Resume" };
    let room = room.reopened();
    let ResumedReview::Open(draft) = room.session().branches().resume_review(id).unwrap() else {
        panic!("the review remains open after releasing its handle");
    };
    assert_eq!(draft.session_revision(), revision);
    let row = Row {
        revision: draft.session_revision() - revision,
        ..Row::new(action, "Open")
    };
    (room, draft, row)
}

fn refused_approval(
    room: &Stockroom,
    (proposal, at): (&MergeProposal<StockSchema>, ProductRevision),
    (actor, subject, presented): (u8, &str, ReviewDigest),
    digest: ReviewDigest,
) -> Row {
    let result = room.session_of(subject).branches().approve_merge(
        room.main(),
        proposal,
        presented,
        at,
        key("refused approval"),
    );
    let denial = result.expect_err("tampered or self-approval");
    let digest_matches = presented == digest;
    let reply = match denial {
        BranchDenial::StaleReview if !digest_matches => "StaleReview",
        BranchDenial::Merge(MergeDenial::Protected(
            BranchProtectionDenial::DistinctApproverRequired,
        )) if digest_matches => "DistinctApproverRequired",
        other => panic!("unexpected approval refusal: {other:?}"),
    };
    let row = Row::approval(actor, digest_matches, reply).at_target(room, at);
    assert!(!row.head_moved, "{reply} moved the target");
    row
}
