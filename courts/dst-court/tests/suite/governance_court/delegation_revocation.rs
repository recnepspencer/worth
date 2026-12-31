//! C4, cascading delegation revocation and monotone expiry: a sealed
//! merge proposal (a previewed plan digest and an approval by the end of
//! a delegation chain) on a branch that requires a distinct approver is
//! rejected once any ancestor grant of the chain is revoked on main, or
//! once the chain's root lapses and the home closes or crashes with the
//! wall clock stepped back into its window. The plan itself is unchanged,
//! so the refusal is the approval's; a standing approver's approval of the
//! same plan still lands. A target that moved after the proposal rejects
//! it as a changed plan.

use std::sync::Arc;
use std::time::Duration;

use dst_court::{Matrix, Rng, Trace};
use worth_query_decl::{Ability, BranchProtection, EntityId, Rights, Timestamp};
use worth_query_host::{Acted, Approval, Grant, GrantTarget, Home, Run, Session, MAIN};
use worth_query_open::RamDisk;

use super::super::governed_home::{
    self, administer, administrator, allow, enter, Edit, Gov, Item, SetClock, OPEN, START,
};
use super::super::matrix_run::run_matrix;

pub const MATRIX: Matrix = Matrix::new(
    "a_lapsed_delegation_rejects_its_sealed_merge_proposal",
    24,
    1,
);

#[test]
fn a_lapsed_delegation_rejects_its_sealed_merge_proposal() {
    run_matrix(&MATRIX, |seed, _, trace| propose(seed, trace));
}

#[derive(Clone, Copy, Debug)]
enum Lapse {
    /// Nothing lapses: the proposal lands.
    Standing,
    /// Grant `level` of the chain (0 is its root) is revoked on main.
    Revoked { level: usize },
    /// The root lapses, a durable write follows, and the home closes (or
    /// crashes) with the clock stepped back into the root's window.
    Expired { crash: bool },
    /// The target moves after the proposal was sealed.
    Moved,
}

struct Proposal {
    disk: RamDisk,
    clock: Arc<SetClock>,
    /// `None` only while the home restarts.
    process: Option<Home<Gov>>,
    admin: EntityId,
    merger: EntityId,
    feature: worth_query_host::BranchId,
    chain: Vec<(EntityId, EntityId)>,
}

fn propose(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let depth = rng.range(1, 3) as usize;
    let lapse = match rng.index(4) {
        0 => Lapse::Standing,
        1 => Lapse::Revoked {
            level: rng.index(depth),
        },
        2 => Lapse::Expired {
            crash: rng.chance(1, 2),
        },
        _ => Lapse::Moved,
    };
    trace.op(0, format!("a chain {depth} deep, {lapse:?}"));
    let mut proposal = Proposal::create(depth);
    let plan = (proposal.on(proposal.merger).branches())
        .review(worth_query_host::ReviewTarget::Merge(proposal.feature))
        .expect("previews");
    let digest = plan.digest().expect("merge digest");
    let approver = proposal.chain.last().expect("a chain").0;
    let approval = (proposal.on(approver).branches())
        .approve(plan.proposal().expect("merge proposal"))
        .expect("the chain's end approves");
    proposal.lapse(lapse);
    let merger = proposal.on(proposal.merger);
    let head = merger.pin().expect("pins").commit();
    let merged = merger
        .branches()
        .merge_branch(proposal.feature, Some(digest), Some(&approval));
    trace.note(format!(
        "{:?}",
        merged.as_ref().map(drop).map_err(|error| error.spec().code)
    ));
    let replanned = (merger.branches())
        .review(worth_query_host::ReviewTarget::Merge(proposal.feature))
        .expect("previews")
        .digest()
        .expect("replanned digest");
    match lapse {
        Lapse::Standing => {
            merged.expect("a standing proposal lands");
        }
        Lapse::Moved => {
            assert!(
                merged.is_err(),
                "a proposal sealed before the target moved lands"
            );
            assert_ne!(replanned, digest, "the moved target changed the plan");
        }
        Lapse::Revoked { .. } | Lapse::Expired { .. } => {
            assert!(
                matches!(merged, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
                "{merged:?}"
            );
            assert_eq!(
                merger.pin().expect("pins").commit(),
                head,
                "a refused merge lands nothing"
            );
            assert_eq!(
                replanned, digest,
                "the plan is unchanged: the approval was refused"
            );
            let reapproved = proposal
                .on(approver)
                .branches()
                .approve(plan.proposal().expect("merge proposal"));
            assert!(reapproved.is_err(), "the lapsed chain's end approves again");
            standing_approval_lands(&proposal, &merger, &plan);
        }
    }
}

/// A standing approver's approval of the same plan lands it.
fn standing_approval_lands(
    proposal: &Proposal,
    merger: &Session<Gov>,
    plan: &worth_query_host::ConflictReview<Gov>,
) {
    let digest = plan.digest().expect("merge digest");
    let backup = governed_home::register(proposal.home(), "backup");
    enter(proposal.home(), backup, MAIN);
    enter(proposal.home(), backup, proposal.feature);
    reads_the_feature(proposal.home(), backup, "backup reads");
    allow(
        proposal.home(),
        "backup approves",
        backup,
        &[Ability::Approve],
        GrantTarget::Branch(MAIN),
    );
    let approval: Approval = (proposal.on(backup).branches())
        .approve(plan.proposal().expect("merge proposal"))
        .expect("a standing approver approves");
    (merger.branches())
        .merge_branch(proposal.feature, Some(digest), Some(&approval))
        .expect("the same plan lands under a standing approval");
}

/// An approval stands only behind a change its approver reads: `who`
/// reads the open rows the feature lands, by a grant of its own outside
/// the delegation chain.
fn reads_the_feature(home: &Home<Gov>, who: EntityId, label: &str) {
    allow(home, label, who, &[Ability::Read], GrantTarget::Scope(OPEN));
}

impl Proposal {
    /// A protected main, a feature branch holding one open item, a merger,
    /// and a chain of `depth` delegated approve grants on main whose root
    /// lapses five seconds from now.
    fn create(depth: usize) -> Self {
        let (disk, clock) = (RamDisk::new(), Arc::new(SetClock::at(START)));
        let home = governed_home::open(&disk, &clock);
        let admin = administrator(&home, MAIN);
        let protection = BranchProtection::open().require_distinct_approver();
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protect(MAIN, protection)
            .expect("protects main");
        let feature = (home.session(admin).expect("a session").branches())
            .create("feature")
            .expect("forks");
        administer(&home, admin, feature);
        let author = home.session(admin).expect("a session");
        author.branches().switch(feature).expect("switches");
        author
            .act(Run::fresh(author.principal(), Edit {}), |w, _| {
                w.in_scope(OPEN).insert(Item { amount: 5, cost: 5 })
            })
            .and_then(Acted::executed)
            .expect("the feature lands an item");
        let merger = governed_home::register(&home, "merger");
        allow(
            &home,
            "merger rows",
            merger,
            &[Ability::Read, Ability::Write],
            GrantTarget::Scope(OPEN),
        );
        let mut proposal = Self {
            disk,
            clock,
            process: Some(home),
            admin,
            merger,
            feature,
            chain: Vec::new(),
        };
        enter(proposal.home(), merger, MAIN);
        enter(proposal.home(), merger, feature);
        proposal.delegate(depth);
        proposal
    }

    /// The delegation chain: each link attenuates its parent exactly.
    fn delegate(&mut self, depth: usize) {
        let lapses = Timestamp::from_unix_micros(START + 5_000_000);
        let approve = Rights::of(&[Ability::Approve]);
        let (mut parent, mut chain) = (None, Vec::new());
        for level in 0..=depth {
            let who = governed_home::register(self.home(), &format!("delegate {level}"));
            enter(self.home(), who, MAIN);
            enter(self.home(), who, self.feature);
            reads_the_feature(self.home(), who, &format!("delegate {level} reads"));
            let id = worth_query_host::grant_named(format!("approve {level}").as_bytes());
            let mut grant =
                Grant::allow(id, who, approve, GrantTarget::Branch(MAIN)).expiring_at(lapses);
            if level < depth {
                grant = grant.delegable();
            }
            if let Some(parent) = parent {
                grant = grant.delegated_from(parent);
            }
            self.home()
                .govern(|tx| tx.grant(&grant))
                .map(|_| ())
                .expect("delegates");
            chain.push((who, id));
            parent = Some(id);
        }
        self.chain = chain;
    }

    fn home(&self) -> &Home<Gov> {
        self.process.as_ref().expect("an open home")
    }

    fn on(&self, who: EntityId) -> Session<Gov> {
        self.home().session(who).expect("a session opens")
    }

    fn lapse(&mut self, lapse: Lapse) {
        match lapse {
            Lapse::Standing => {}
            Lapse::Revoked { level } => {
                let (_, grant) = self.chain[level];
                self.home()
                    .govern(|tx| tx.revoke(GrantTarget::Branch(MAIN), grant))
                    .map(|_| ())
                    .expect("revokes");
            }
            Lapse::Expired { crash } => {
                self.clock.forward(Duration::from_secs(6));
                // A durable write carries the instant the root lapsed at.
                governed_home::register(self.home(), "after the lapse");
                let home = self.process.take().expect("an open home");
                if !crash {
                    home.close().expect("closes");
                }
                drop(home);
                self.clock.back(Duration::from_secs(4));
                self.process = Some(governed_home::open(&self.disk, &self.clock));
            }
            Lapse::Moved => {
                let main = self.on(self.admin);
                main.branches().switch(MAIN).expect("switches");
                main.act(Run::fresh(main.principal(), Edit {}), |w, _| {
                    w.in_scope(OPEN).insert(Item { amount: 6, cost: 6 })
                })
                .and_then(Acted::executed)
                .expect("main moves");
            }
        }
    }
}
