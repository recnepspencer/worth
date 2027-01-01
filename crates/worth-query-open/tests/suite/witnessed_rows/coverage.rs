//! A join over settled pairs, keyed by both of their ends. Its pages tell of
//! the pairs that could have met and of no others, and of what each of those
//! was itself waiting for.
use worth_query_decl::lowering::WitnessedProducer;
use worth_query_ops::OpsReadExt;
mod receipts;

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{Draft, Error, GrantTarget, Home, Session, MAIN};
use worth_query_open::{Below, RamDisk, RamMedia, Reached};
use worth_query_ops::{Gap, UndecidedReason};

use super::neighbours::{Placed, Review, ReviewPaths, Reviewed, ReviewedOpen, Reviews};
use super::paths::{
    Container, Inner, Members, Override, Overrides, PlacePaths, PlacedPath, PlacedPathOpen,
    ProjectedAreas, Root, Step, Supply, Unplaced,
};
use super::{DENIED, OWNERS};
use crate::suite::fixture::{config, entrant, grant, OWNER};

/// Someone who may inspect what is placed under one root.
#[derive(WorthEntity)]
#[worth(name = "assembly.inspector")]
pub struct Inspector {
    #[worth(weak_ref = "inspected assembly")]
    pub root: EntityRef<Root>,
    /// Below zero none of their assignments can be decided.
    pub grade: i64,
}

/// A sign-off by one inspector in one review.
#[derive(WorthEntity)]
#[worth(name = "assembly.approval")]
pub struct Approval {
    #[worth(weak_ref = "approved in")]
    pub review: EntityRef<Review>,
    #[worth(weak_ref = "approved by")]
    pub inspector: EntityRef<Inspector>,
}

#[derive(WorthIndex)]
#[worth(name = "assembly.inspectors", on = Inspector, ordered(root))]
pub struct Inspectors;

#[derive(WorthIndex)]
#[worth(name = "assembly.reviewed_in", on = Reviewed, ordered(review))]
pub struct ReviewedIn;

#[derive(WorthIndex)]
#[worth(name = "assembly.approved_in", on = Approval, ordered(review))]
pub struct ApprovedIn;

#[derive(WorthIndex)]
#[worth(name = "assembly.assigned", on = Assigned, ordered(review, inspector))]
pub struct Assignments;

#[derive(WorthIndex)]
#[worth(name = "assembly.approvals", on = Approval, ordered(review, inspector))]
pub struct Approvals;

#[derive(WorthSettledRow)]
#[worth(
    name = "assembly.approved",
    key(reviewed, approval),
    witnessed_by(reviewed, approval)
)]
pub struct Approved {
    pub reviewed: SettledRef<Reviewed>,
    pub approval: EntityRef<Approval>,
    pub pose: i64,
}

#[derive(WorthPairProducer)]
#[worth(
    name = "assembly.approve_paths", left = ReviewedIn, right = ApprovedIn, row = Approved,
    reads(Reviewed::POSE)
)]
pub struct ApprovePaths;

#[derive(WorthSettledRow)]
#[worth(
    name = "assembly.assignment",
    key(inspector, review),
    witnessed_by(inspector, review)
)]
pub struct Assigned {
    pub inspector: EntityRef<Inspector>,
    pub review: EntityRef<Review>,
    pub grade: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "assembly.unassigned")]
pub enum Unassigned {
    #[worth(say = "no grade")]
    NoGrade,
}

#[derive(WorthPairProducer)]
#[worth(
    name = "assembly.assign", refusal = Unassigned, left = Inspectors, right = Reviews, row = Assigned,
    reads(Inspector::GRADE)
)]
pub struct Assign;

#[derive(WorthSettledRow)]
#[worth(
    name = "assembly.countersigned",
    key(assigned, approval),
    witnessed_by(assigned, approval)
)]
pub struct Countersigned {
    pub assigned: SettledRef<Assigned>,
    pub approval: EntityRef<Approval>,
    pub grade: i64,
}

#[derive(WorthPairProducer)]
#[worth(
    name = "assembly.countersign", left = Assignments, right = Approvals, row = Countersigned,
    reads(Assigned::GRADE)
)]
pub struct Countersign;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "assembly.approve_op")]
#[repr(u8)]
pub enum ApproveOp {
    SeedWorld {
        owner_raw: u64,
    } = 1,
    SetStepOffset {
        step: EntityRef<Step>,
        offset: i64,
    } = 2,
    SeedReceipt {
        within_reach: bool,
    } = 3,
    UpdateAndInsertInspector {
        inspector: EntityRef<Inspector>,
        root: EntityRef<Root>,
    } = 4,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.approve_out",version=1,life=owner)]
pub struct ApproveOut {
    pub roots: worth_query_decl::BoundedVec<EntityRef<Root>, 4096>,
    pub reviews: worth_query_decl::BoundedVec<EntityRef<Review>, 4096>,
    pub steps: worth_query_decl::BoundedVec<EntityRef<Step>, 4096>,
    pub inspectors: worth_query_decl::BoundedVec<EntityRef<Inspector>, 4096>,
    pub approvals: worth_query_decl::BoundedVec<EntityRef<Approval>, 4096>,
}

#[worth_query_host::action(
    name = "assembly.approve",
    writes(Container, Root, Step, Inner, Review, Inspector, Approval)
)]
pub fn approve(
    d: &mut Draft<'_, Approving, Approve>,
    ops: worth_query_decl::BoundedVec<ApproveOp, 4096>,
) -> Result<ApproveOut, Error> {
    let mut out = ApproveOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            ApproveOp::SeedWorld { owner_raw } => {
                let owner = ScopeKey::__from_raw_storage(owner_raw);
                let d = d.in_scope(OWNERS[0]);
                let container = d.insert(Container { size: 1 })?;
                let inside = d.insert(Container { size: 1 })?;
                let root = d.insert(Root { container })?;
                let step = |container, offset| Step {
                    container,
                    offset,
                    cost: 0,
                };
                d.insert(step(container, 100))?;
                let refused = d.in_scope(owner).insert(step(container, 20))?;
                d.relate::<Inner>(refused, inside)?;
                d.insert(step(inside, 3))?;
                let review = d.insert(Review { root })?;
                let elsewhere = d.insert(Root { container: inside })?;
                let mut approve_one = |root, grade| {
                    let inspector = d.insert(Inspector { root, grade })?;
                    d.insert(Approval { review, inspector })
                };
                let approvals = [
                    approve_one(root, 7)?,
                    approve_one(root, -1)?,
                    approve_one(elsewhere, 7)?,
                ];
                out.reviews.try_push(review)?;
                out.steps.try_push(refused)?;
                out.approvals.try_extend(approvals)?;
            }
            ApproveOp::SetStepOffset { step, offset } => d.set(step, Step::OFFSET, offset)?,
            ApproveOp::SeedReceipt { within_reach } => {
                let d = d.in_scope(OWNERS[0]);
                let container = d.insert(Container { size: 1 })?;
                let root = d.insert(Root { container })?;
                let elsewhere = d.insert(Root { container })?;
                let inspector = d.insert(Inspector { root, grade: 1 })?;
                let root_of_review = if within_reach { root } else { elsewhere };
                let review = d.in_scope(DENIED).insert(Review {
                    root: root_of_review,
                })?;
                out.roots.try_push(root)?;
                out.inspectors.try_push(inspector)?;
                out.reviews.try_push(review)?;
            }
            ApproveOp::UpdateAndInsertInspector { inspector, root } => {
                d.set(inspector, Inspector::GRADE, 2)?;
                let added = d.in_scope(OWNERS[0]).insert(Inspector { root, grade: 3 })?;
                out.inspectors.try_push(added)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Approving;
    name: "assembly.approving",




    declare: [ReviewPaths, ApprovePaths, Assign, Countersign, Members, Overrides, ProjectedAreas, Placed, Reviews, Inspectors, ReviewedIn,
        ApprovedIn, Assignments, Approvals, Container, Root, Step, Override, Review, Inspector, Approval, PlacedPath, Reviewed, Approved, Assigned, Countersigned, Approve, PlacePaths, Inner, Supply],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// One root under review with a member that is placed, and one that refuses
/// with another member below it.
struct World {
    home: Home<Approving>,
    author: Session<Approving>,
    /// Placed, refused, and below the refused one.
    reviewed: [SettledRef<Reviewed>; 3],
    /// By an inspector who is assigned, by one whose assignment refuses, and
    /// by one of another assembly.
    approvals: [EntityRef<Approval>; 3],
}

fn edit(author: &Session<Approving>, ops: Vec<ApproveOp>) -> ApproveOut {
    let acted = author.act(Approve {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    });
    acted.unwrap()
}

/// Opens or reopens the program on `disk`, its author owning every scope.
fn open(disk: &RamDisk) -> (Home<Approving>, Session<Approving>) {
    let home = worth_query_open::HomeBuilder::<Approving>::new(RamMedia::new(disk), config())
        .bind_path_producer::<PlacePaths>(|reads, at| {
            let offset = reads.read_field(at.step, Step::OFFSET)?;
            if offset < 0 {
                return Err(Unplaced::MissingPose.into());
            }
            let pose = at.parent.map_or(0, |above| above.pose) + offset;
            let area = SpatialBox::new([pose as f64; 3], [pose as f64; 3]).unwrap();
            Ok(Some(Reached {
                row: PlacedPathOpen { pose, area },
                below: Below::Declared,
            }))
        })
        .bind_pair_producer::<ReviewPaths>(
            |reads, path, _| {
                let pose = reads.read_field(path, PlacedPath::POSE)?;
                Ok(Some(ReviewedOpen { pose }))
            },
            (),
        )
        .bind_pair_producer::<ApprovePaths>(
            |reads, reviewed, _| {
                let pose = reads.read_field(reviewed, Reviewed::POSE)?;
                Ok(Some(ApprovedOpen { pose }))
            },
            (),
        )
        .bind_pair_producer::<Assign>(
            |reads, inspector, _| {
                let grade = reads.read_field(inspector, Inspector::GRADE)?;
                if grade < 0 {
                    return Err(Unassigned::NoGrade.into());
                }
                Ok(Some(AssignedOpen { grade }))
            },
            (),
        )
        .bind_pair_producer::<Countersign>(
            |reads, assigned, _| {
                let grade = reads.read_field(assigned, Assigned::GRADE)?;
                Ok(Some(CountersignedOpen { grade }))
            },
            (),
        )
        .open()
        .unwrap()
        .0;
    let author = entrant(&home, "author");
    grant(&home, ("on main", author), OWNER, GrantTarget::Branch(MAIN));
    for scope in OWNERS.into_iter().chain([DENIED]) {
        let label = format!("author in {}", scope.get());
        grant(&home, (&label, author), OWNER, GrantTarget::Scope(scope));
    }
    let author = home.session(author).unwrap();
    (home, author)
}

impl World {
    /// The refused member belongs to `owner`.
    fn new(owner: ScopeKey) -> Self {
        let (home, author) = open(&RamDisk::new());
        let seeded = edit(
            &author,
            vec![ApproveOp::SeedWorld {
                owner_raw: owner.get(),
            }],
        );
        let review = seeded.reviews[0];
        let refused = seeded.steps[0];
        let approvals = [
            seeded.approvals[0],
            seeded.approvals[1],
            seeded.approvals[2],
        ];
        let pin = author.pin().unwrap();
        let page = pin
            .pairs::<ReviewPaths>(worth_query_ops::PairQuery::Right(review))
            .unwrap();
        let rows = page.complete().unwrap();
        let reviewed = [100, 20, 23].map(|pose| {
            let found = rows.iter().find(|row| row.1.decode().unwrap().pose == pose);
            found.unwrap().0
        });
        edit(
            &author,
            vec![ApproveOp::SetStepOffset {
                step: refused,
                offset: -1,
            }],
        );
        Self {
            home,
            author,
            reviewed,
            approvals,
        }
    }

    fn reader(&self) -> Session<Approving> {
        let who = entrant(&self.home, "reader");
        for scope in OWNERS {
            let label = format!("reader in {}", scope.get());
            let target = GrantTarget::Scope(scope);
            grant(&self.home, (&label, who), &[Ability::Read], target);
        }
        self.home.session(who).unwrap()
    }
}

/// What a page misses, each reason of a producer once.
fn told(gaps: &[Gap]) -> Vec<(&'static str, UndecidedReason)> {
    let told = gaps.iter().map(|gap| (gap.producer, gap.reason.clone()));
    let mut told: Vec<_> = told.collect();
    told.dedup();
    told
}

fn refused(reason: &impl ProducerRefusal) -> UndecidedReason {
    UndecidedReason::Refused(worth_relational::Refusal::encode(reason).unwrap())
}

#[test]
fn an_end_keyed_by_two_fields_is_told_only_of_partners_with_both() {
    let world = World::new(OWNERS[1]);
    let pin = world.reader().pin().unwrap();
    // All three share their review, and each names its own inspector.
    let of = |at: usize| {
        let page = pin.pairs::<Countersign>(worth_query_ops::PairQuery::Right(world.approvals[at]));
        page.unwrap()
    };
    assert_eq!(of(0).complete().unwrap()[0].1.decode().unwrap().grade, 7);
    assert!(of(1).complete().is_err());
    let (rows, gaps) = of(1).into_parts();
    assert!(rows.is_empty());
    let input = (Countersign::NAME, UndecidedReason::Input);
    assert_eq!(
        told(&gaps),
        [(Assign::NAME, refused(&Unassigned::NoGrade)), input]
    );
    assert!(of(2).complete().unwrap().is_empty());
}

#[test]
fn an_undecided_end_tells_what_it_was_itself_waiting_for() {
    let world = World::new(OWNERS[1]);
    let pin = world.reader().pin().unwrap();
    let of = |at: usize| {
        let page = pin
            .pairs::<ApprovePaths>(worth_query_ops::PairQuery::Left(world.reviewed[at]))
            .unwrap();
        let (rows, gaps) = page.into_parts();
        (rows.len(), told(&gaps))
    };
    assert_eq!(of(0), (3, vec![]));
    let approved = (ApprovePaths::NAME, UndecidedReason::Input);
    let missing = (PlacePaths::NAME, refused(&Unplaced::MissingPose));
    let reviewed = (ReviewPaths::NAME, UndecidedReason::Input);
    let waiting = vec![approved.clone(), missing.clone(), reviewed.clone()];
    assert_eq!(of(1), (0, waiting));
    // The member below names the one above it, which holds the reason.
    let ancestor = (PlacePaths::NAME, UndecidedReason::Ancestor);
    assert_eq!(of(2), (0, vec![approved, missing, ancestor, reviewed]));
}

#[test]
fn an_undecided_end_the_reader_cannot_see_is_told_of_to_nobody() {
    let world = World::new(DENIED);
    let missed = |session: &Session<Approving>| {
        let pin = session.pin().unwrap();
        [1, 2].map(|at| {
            let page =
                pin.pairs::<ApprovePaths>(worth_query_ops::PairQuery::Left(world.reviewed[at]));
            told(&page.unwrap().into_parts().1).len()
        })
    };
    assert_eq!(missed(&world.reader()), [0, 0]);
    assert_eq!(missed(&world.author), [3, 4]);
}
