//! C3, post-merge separation of duties and conflict of interest:
//! complementary edges created on separate branches are judged on the
//! merged graph. A payment initiated by a clerk whose proxy is the reader
//! is withheld from the reader by a two-hop path rule once one branch
//! records the initiation and another the proxy; a payment the reader
//! initiated may not be written by the reader once the initiation edge
//! merges beside an approval the reader made on a branch that knew of no
//! initiation. Neither proxy-path branch alone denies, the approving
//! branch admits the approval, and whichever order the branches merge in,
//! the merged graph denies.

use std::sync::Arc;

use dst_court::{Matrix, Rng, Trace};
use worth_authz::{
    Ability, FieldPolicy, Grant, GrantTarget, Hop, PathRule, RebacPolicy, RelationKind, Rights,
};
use worth_home::{ForkNote, Home, HomeConfig, MergeOptions};
use worth_id::{BranchId, EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{AspectDecl, DurabilityPolicy, RelationDecl, Schema, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp, Value};

use super::super::matrix_run::run_matrix;

const PAYMENT: TableId = TableId::new(70);
const STAFF: TableId = TableId::new(71);
const AMOUNT: SchemaAspectId = SchemaAspectId::new(70);
const BADGE: SchemaAspectId = SchemaAspectId::new(71);
/// Payment -> the staff member who initiated it.
const INITIATED: u32 = 70;
/// Staff -> the staff member acting as their proxy.
const PROXY: u32 = 71;
const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(1);

pub const MATRIX: Matrix =
    Matrix::new("complementary_branch_edges_deny_on_the_merged_graph", 16, 1);

#[test]
fn complementary_branch_edges_deny_on_the_merged_graph() {
    run_matrix(&MATRIX, |seed, _, trace| separate(seed, trace));
}

fn schema() -> Schema {
    let both = Rights::of(&[Ability::Read, Ability::Write]);
    let policy = RebacPolicy::new()
        .deny_on_relation(RelationKind::new(INITIATED), Rights::of(&[Ability::Write]))
        .path(
            PathRule::deny(both)
                .hop(Hop::out(RelationKind::new(INITIATED)))
                .hop(Hop::out(RelationKind::new(PROXY))),
        );
    Schema::builder()
        .table(PAYMENT)
        .table(STAFF)
        .aspect(AspectDecl::fields(AMOUNT, PAYMENT, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(BADGE, STAFF, &[FieldPolicy::Open]))
        .relation(RelationDecl::new(INITIATED, PAYMENT, STAFF))
        .relation(RelationDecl::new(PROXY, STAFF, STAFF))
        .policy(policy)
        .build()
        .expect("the duties schema is valid")
}

/// Which complementary pair the seed splits across two branches.
#[derive(Clone, Copy, Debug)]
enum Pair {
    /// Branch A: payment -INITIATED-> clerk; branch B: clerk -PROXY-> reader.
    ProxyPath,
    /// Branch A: payment -INITIATED-> reader; branch B: the reader approves.
    SelfApproval,
}

struct Duties {
    home: Home,
    reader: EntityId,
    clerk: EntityId,
    payment: EntityId,
}

fn separate(seed: u64, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let pair = [Pair::ProxyPath, Pair::SelfApproval][rng.index(2)];
    let order_ab = rng.chance(1, 2);
    let only_one = rng.chance(1, 4);
    trace.op(
        0,
        format!("{pair:?}, A first {order_ab}, only one branch merges {only_one}"),
    );
    let duties = Duties::create();
    let (a, b) = (duties.fork(), duties.fork());
    let (payment, reader, clerk) = (duties.payment, duties.reader, duties.clerk);
    match pair {
        Pair::ProxyPath => duties.admin(a, |tx| tx.relate(INITIATED, payment, clerk)),
        Pair::SelfApproval => duties.admin(a, |tx| tx.relate(INITIATED, payment, reader)),
    }
    match pair {
        Pair::ProxyPath => {
            duties.admin(b, |tx| tx.relate(PROXY, clerk, reader));
            for branch in [a, b] {
                let alone = (duties.reads(branch), duties.may_write(branch));
                assert_eq!(alone, (true, true), "no branch alone completes the path");
            }
        }
        Pair::SelfApproval => {
            assert!(
                !duties.may_write(a),
                "the initiation denies the initiator's write"
            );
            assert!(
                duties.write(b, 2),
                "the reader approves on a branch with no initiation"
            );
        }
    }
    let merged: Vec<BranchId> = match (order_ab, only_one) {
        (true, false) => vec![a, b],
        (false, false) => vec![b, a],
        (true, true) => vec![a],
        (false, true) => vec![b],
    };
    for branch in &merged {
        let landed = duties
            .home
            .merge_branch(MAIN, *branch, &MergeOptions::default(), None);
        landed.expect("an ungoverned merge of disjoint edges lands");
    }
    let complete = merged.len() == 2;
    let (reads, writes) = (duties.reads(MAIN), duties.may_write(MAIN));
    trace.note(format!(
        "on the merged graph: reads {reads}, writes {writes}"
    ));
    match pair {
        Pair::ProxyPath => assert_eq!(
            (reads, writes),
            (!complete, !complete),
            "the proxy path decides"
        ),
        Pair::SelfApproval => {
            assert!(reads, "self-approval withholds no read");
            let initiated = merged.contains(&a);
            assert_eq!(
                writes, !initiated,
                "the initiation on the merged graph denies the reader's write"
            );
        }
    }
}

impl Duties {
    fn create() -> Self {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
        let config = HomeConfig::new(HomeId::from_bytes([0xDA; 16]), clock)
            .birth_key(crate::suite::birth_key());
        let home = Home::open(RamMedia::new(&RamDisk::new()), schema(), config)
            .expect("the duties home opens")
            .0;
        let ((reader, clerk, payment), _) = home
            .act(MAIN, |tx| {
                let staff = |tx: &mut worth_relational::Tx, badge: i64| {
                    let who = tx.create(STAFF, 0, SCOPE)?;
                    tx.put(who, BADGE, vec![Value::Int(badge)])?;
                    tx.set_principal(who, true)?;
                    Ok::<_, worth_relational::Error>(who)
                };
                let (reader, clerk) = (staff(tx, 1)?, staff(tx, 2)?);
                let payment = tx.create(PAYMENT, 0, SCOPE)?;
                tx.put(payment, AMOUNT, vec![Value::Int(1)])?;
                let rows = Rights::of(&[Ability::Read, Ability::Write]);
                tx.grant(&Grant::allow(
                    EntityId::new(TableId::new(72), 1, 0),
                    reader,
                    rows,
                    GrantTarget::Scope(SCOPE),
                ))?;
                Ok((reader, clerk, payment))
            })
            .expect("the world lands");
        let duties = Self {
            home,
            reader,
            clerk,
            payment,
        };
        duties.lifecycle(MAIN);
        duties
    }

    fn fork(&self) -> BranchId {
        let branch = (self.home)
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .expect("forks");
        self.lifecycle(branch);
        branch
    }

    /// Lets the reader enter and commit to `branch`.
    fn lifecycle(&self, branch: BranchId) {
        let id = EntityId::new(TableId::new(73), branch.get(), 0);
        let rights = Rights::of(&[Ability::Enter, Ability::Commit]);
        let grant = Grant::allow(id, self.reader, rights, GrantTarget::Branch(branch));
        self.home.act(MAIN, |tx| tx.grant(&grant)).expect("grants");
    }

    fn admin(
        &self,
        branch: BranchId,
        edit: impl FnOnce(&mut worth_relational::Tx) -> Result<(), worth_relational::Error>,
    ) {
        self.home
            .act(branch, edit)
            .expect("the administrator's edge lands");
    }

    /// Whether the reader sees the payment on `branch`.
    fn reads(&self, branch: BranchId) -> bool {
        let view = self.home.view(branch, self.reader, None).expect("a view");
        view.get(self.payment, AMOUNT).expect("reads").is_some()
    }

    /// Whether the reader's write of `amount` to the payment on `branch`
    /// commits.
    fn write(&self, branch: BranchId, amount: i64) -> bool {
        let Ok(mut tx) = self.home.begin(branch, Some(self.reader.into())) else {
            return false;
        };
        if tx
            .put(self.payment, AMOUNT, vec![Value::Int(amount)])
            .is_err()
        {
            return false;
        }
        self.home.commit(tx).into_result().is_ok()
    }

    /// Whether the reader may write the payment on `branch`, probed on a
    /// throwaway fork of it so the probe moves nothing it judges.
    fn may_write(&self, branch: BranchId) -> bool {
        let probe = (self.home)
            .fork(branch, DurabilityPolicy::MemoryOnly, ForkNote::None)
            .expect("forks a probe");
        self.lifecycle(probe);
        self.write(probe, 99)
    }
}
