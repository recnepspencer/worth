//! A quorum under concurrent revocation. A merge asks two reviewers to
//! stand behind it; while it runs, at a seeded reading of its clock,
//! another thread ends what one reviewer's approval rests on. Whichever
//! the home orders first, the merge answers as if the two had run one after
//! the other: an approval that ended before it counts for nothing and is
//! never recorded, and one that ended after it stood. Only the two racing
//! for the same instant answer a conflict, which trying again resolves.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU8;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

use dst_court::{Matrix, Rng, Trace};
use worth_authz::{
    Ability, BranchPolicyId, BranchProtection, Error as AuthzError, FieldPolicy, Grant,
    GrantTarget, QuorumExpr, RebacPolicy, Rights, RuleId,
};
use worth_home::{ForkNote, Home, HomeConfig, MergeOptions, Receipt};
use worth_id::{BranchId, EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, AspectDecl, BranchPolicyDecl, ConflictReason, DurabilityPolicy,
    Error, Resolutions, Schema, Sharing, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{Clock, Timestamp, Value};

use super::dock_interleavings::Interleave;
use super::matrix_run::run_matrix;
use super::unbounded_work;

pub const MATRIX: Matrix = Matrix::new(
    "a_quorum_counts_only_approvals_standing_when_it_lands",
    96,
    1,
);

const ITEM: TableId = TableId::new(1);
const PRICE: SchemaAspectId = SchemaAspectId::new(1);
const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);
const POLICY: BranchPolicyId = BranchPolicyId::new(1);
const REVIEW: RuleId = RuleId::new(1);
const NEEDED: usize = 2;
/// Writes the source and merges it.
const LANDER: u64 = 0;
/// A reader of the branch's accounts, who approves nothing.
const AUDITOR: u64 = 9;
/// How long a merge is held at a clock reading for the revocation. One
/// still waiting then is ordered after whatever the merge holds.
const HELD: Duration = Duration::from_millis(50);
/// Past every reading a merge takes.
const READINGS: usize = 4;

/// What a reviewer's approval stops resting on.
#[derive(Clone, Copy, Debug)]
enum Ended {
    Approve,
    Reading,
    Active,
}

/// What the matrix reached, counted.
type Reached = BTreeMap<&'static str, usize>;

#[test]
fn a_quorum_counts_only_approvals_standing_when_it_lands() {
    let reached = RefCell::new(Reached::new());
    run_matrix(&MATRIX, |seed, _, trace| {
        let outcome = race(&mut Rng::new(seed), trace);
        trace.note(outcome);
        *reached.borrow_mut().entry(outcome).or_default() += 1;
    });
    let reached = reached.into_inner();
    eprintln!("approval_revocation coverage: {reached:?}");
    if std::env::var("WORTH_DST_SEED").is_err() {
        assert_eq!(reached.len(), 5, "every order is reached: {reached:?}");
    }
}

fn race(rng: &mut Rng, trace: &mut Trace) -> &'static str {
    let reviewers: Vec<u64> = (1..=rng.range(2, 3)).collect();
    let ending = *rng.pick(&reviewers).expect("a reviewer");
    let ended = *rng
        .pick(&[Ended::Approve, Ended::Reading, Ended::Active])
        .expect("a way an approval ends");
    let (diverged, nth) = (rng.chance(1, 2), rng.index(READINGS));
    trace.op(
        0,
        format!(
            "{ended:?} of {ending} of {reviewers:?} ends at reading {nth}, diverged: {diverged}"
        ),
    );
    let clock = Interleave::starting(Timestamp::from_unix_micros(1_000_000));
    let home = reviewed(&clock, &reviewers);
    let source = proposed(&home, diverged);
    let reviewing = home
        .preview_merge(MAIN, source, &Resolutions::new(), &unbounded_work())
        .expect("previews")
        .proposal;
    for &reviewer in &reviewers {
        home.record_approval(who(reviewer), &reviewing)
            .expect("approves");
    }
    let before = home.branch(MAIN).expect("main").head();
    let revoked = arm(&home, &clock, nth, (ending, ended));
    let options = MergeOptions {
        actor: Some(who(LANDER)),
        ..MergeOptions::default()
    };
    let merge = || home.merge_branch(MAIN, source, &options, None);
    let first = merge();
    let revoked = settled(&clock, &revoked);
    // A merge judged before the approval ended and published after it is
    // told its reads moved; tried again, it is judged after.
    let fenced = matches!(first, Err(Error::Conflict(ConflictReason::ReadSetChanged)));
    let merged = if fenced { merge() } else { first };
    let standing = |landed: u64| -> BTreeSet<EntityId> {
        let ended_first = revoked.lsn() < landed;
        let stands = |reviewer: &&u64| !(ended_first && **reviewer == ending);
        reviewers
            .iter()
            .filter(stands)
            .map(|reviewer| who(*reviewer))
            .collect()
    };
    let merged = match merged {
        Ok(merged) => merged,
        Err(Error::Authz(AuthzError::QuorumUnmet {
            branch: MAIN,
            rule: REVIEW,
        })) => {
            assert!(standing(u64::MAX).len() < NEEDED, "a met quorum is refused");
            assert_eq!(home.branch(MAIN).expect("main").head(), before);
            return match fenced {
                true => "refused once tried again: the quorum fell in between",
                false => "refused: the quorum fell first",
            };
        }
        Err(other) => panic!("the race answers {other:?}"),
    };
    let standing = standing(merged.lsn());
    assert!(
        standing.len() >= NEEDED,
        "an ended approval carried the quorum"
    );
    assert_eq!(
        recorded(&home, &merged),
        standing,
        "who stood behind the merge"
    );
    match (standing.len() == reviewers.len(), fenced) {
        (true, true) => panic!("a merge tried again still counts the ended approval"),
        (true, false) => "landed: the approval ended after",
        (false, true) => "landed once tried again, without the approval that ended in between",
        (false, false) => "landed without the approval that ended first",
    }
}

/// Ends `ending`'s approval on another thread at the `nth` clock reading
/// from now, which waits for it no longer than [`HELD`].
fn arm(
    home: &Arc<Home>,
    clock: &Interleave,
    nth: usize,
    (ending, ended): (u64, Ended),
) -> Receiver<Receipt> {
    let (done, revoked) = channel();
    let (reached, waited) = channel();
    let home = Arc::clone(home);
    clock.arm(nth, move || {
        std::thread::spawn(move || {
            let receipt = end(&home, ending, ended);
            // The merge may have gone on without it.
            reached.send(()).ok();
            done.send(receipt).expect("the racing test waits for it");
        });
        waited.recv_timeout(HELD).ok();
    });
    revoked
}

/// The revocation's receipt, run now if the merge read the clock too few
/// times to reach it.
fn settled(clock: &Interleave, revoked: &Receiver<Receipt>) -> Receipt {
    for _ in 0..=READINGS {
        clock.wall().expect("a reading");
    }
    revoked
        .recv_timeout(Duration::from_secs(30))
        .expect("the revocation lands within its budget")
}

fn end(home: &Home, reviewer: u64, ended: Ended) -> Receipt {
    let ((), receipt) = home
        .act(MAIN, |tx| match ended {
            Ended::Approve => tx.revoke(
                GrantTarget::Branch(MAIN),
                id(reviewer, GrantTarget::Branch(MAIN)),
            ),
            Ended::Reading => tx.revoke(
                GrantTarget::Scope(SCOPE),
                id(reviewer, GrantTarget::Scope(SCOPE)),
            ),
            Ended::Active => tx.set_principal(who(reviewer), false),
        })
        .expect("the revocation commits");
    receipt
}

fn who(slot: u64) -> EntityId {
    EntityId::new(TableId::new(90), slot, 0)
}

fn id(slot: u64, target: GrantTarget) -> EntityId {
    let place = match target {
        GrantTarget::Branch(_) => 0,
        _ => 100,
    };
    EntityId::new(TableId::new(91), place + slot, 0)
}

fn grant(home: &Home, slot: u64, rights: &[Ability], target: GrantTarget) {
    home.act(MAIN, |tx| {
        tx.set_principal(who(slot), true)?;
        tx.grant(&Grant::allow(
            id(slot, target),
            who(slot),
            Rights::of(rights),
            target,
        ))
    })
    .expect("grants");
}

/// A home whose main takes only merges two of `reviewers` approve.
fn reviewed(clock: &Arc<Interleave>, reviewers: &[u64]) -> Arc<Home> {
    let quorum = QuorumExpr::AtLeast {
        count: NonZeroU8::new(2).expect("two"),
        ability: Ability::Approve,
        distinct_from_authors: true,
    };
    let rule = ApprovalDecl::new(REVIEW, ApprovalTouch::Always, quorum);
    let schema = Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::fields(PRICE, ITEM, &[FieldPolicy::Open]))
        .branch_policy(BranchPolicyDecl::new(POLICY).approval(rule))
        .policy(RebacPolicy::new())
        .build()
        .expect("the reviewed schema is valid");
    let config = HomeConfig::new(HomeId::from_bytes([0xD6; 16]), clock.clone())
        .birth_key(crate::suite::birth_key());
    let home = Home::open(RamMedia::new(&RamDisk::new()), schema, config)
        .expect("opens")
        .0;
    let main = GrantTarget::Branch(MAIN);
    let rows = GrantTarget::Scope(SCOPE);
    grant(
        &home,
        LANDER,
        &[Ability::Enter, Ability::Commit, Ability::Merge],
        main,
    );
    grant(&home, LANDER, &[Ability::Read, Ability::Write], rows);
    for &reviewer in reviewers {
        grant(&home, reviewer, &[Ability::Enter, Ability::Approve], main);
        grant(&home, reviewer, &[Ability::Read], rows);
    }
    grant(
        &home,
        AUDITOR,
        &[Ability::Enter, Ability::Read, Ability::ReadSensitive],
        main,
    );
    Arc::new(home)
}

/// A branch carrying one priced item, main governed and, when `diverged`,
/// moved on since.
fn proposed(home: &Home, diverged: bool) -> BranchId {
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .expect("forks");
    let write = |branch, by| {
        let mut tx = home.begin(branch, by).expect("begins");
        let item = tx.create(ITEM, 0, SCOPE).expect("creates");
        tx.put(item, PRICE, vec![Value::Int(1)]).expect("prices");
        home.commit(tx).into_result().expect("commits");
    };
    write(source, Some(who(LANDER).into()));
    if diverged {
        write(MAIN, None);
    }
    let governed = BranchProtection::open()
        .governed_by(POLICY)
        .forbid_direct_writes();
    home.set_sharing(MAIN, Sharing::Shared(governed), None)
        .expect("governs main");
    source
}

/// The approvers the merge's own commit records.
fn recorded(home: &Home, merged: &Receipt) -> BTreeSet<EntityId> {
    let log = home
        .view(MAIN, who(AUDITOR), None)
        .expect("a view")
        .commit_log(None, 1, 64)
        .expect("a log");
    let account = log.commits.first().expect("the merge's account");
    assert_eq!(Some(account.commit), merged.commit());
    let shown = |field: &worth_authz::DisclosedField| match field.value() {
        Some(Value::Entity(approver)) => *approver,
        other => panic!("an auditor reads every approver, not {other:?}"),
    };
    account.approvers.iter().map(shown).collect()
}
