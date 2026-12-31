//! Compare independent serial and parallel histories, including the
//! dependency delta, row phases and emitted identities on the wire.
mod chains;
mod charges;
mod footprint;
mod histories;
mod lineage;
mod order;
mod overlap;
mod replaced_graphs;
use super::*;
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use worth_id::EntityId;
use worth_ptree::Aabb;
use worth_relational::{EmittedEndpoint, LoggedDelta, NamingScheme};
use worth_value::{DeleteRule, InlineBytes};
const CHILD: SchemaAspectId = SchemaAspectId::new(64);
const STRONG: u32 = 61;
const WEAK: u32 = 62;
const NAMES: u32 = 60;

const ITEM: TableId = TableId::new(60);
const VIA_ITEM: u32 = 60;
const PARENT: SchemaAspectId = SchemaAspectId::new(60);
const POSITION: SchemaAspectId = SchemaAspectId::new(61);
const GRID: SchemaAspectId = SchemaAspectId::new(62);
const SPAN: SchemaAspectId = SchemaAspectId::new(63);

fn parallel() -> ExecutionRequestPolicy {
    ExecutionRequestPolicy::Automatic(8.try_into().unwrap())
}

fn ranked() -> SchemaBuilder {
    ranked_with(RANK, |cell| {
        let [Value::UInt(rank)] = cell else { panic!() };
        worth_value::Footprint::Keys(vec![*rank])
    })
}

fn ranked_with(
    source: SchemaAspectId,
    project: impl Fn(&[Value]) -> worth_value::Footprint + Send + Sync + 'static,
) -> SchemaBuilder {
    let (field, posting) = DerivedDecl::rank_index(MEMBER, RANK, FieldPolicy::Open);
    members()
        .aspect(field)
        .derived(posting.footprint(source, move |cell| Ok(project(cell).into())))
        .aspect(AspectDecl::field(RANK, MEMBER, FieldPolicy::Open))
        .aspect(AspectDecl::field(WINNER, MEMBER, FieldPolicy::Open))
}

fn insert(tx: &mut Tx, team: EntityId, rank: u64, x: i64) -> EntityId {
    let id = tx.create_child(MEMBER, team).unwrap();
    tx.put(id, OWNER, vec![Value::Entity(team)]).unwrap();
    tx.put(id, RANK, vec![Value::UInt(rank)]).unwrap();
    tx.put(id, SCORE, vec![Value::Int(x)]).unwrap();
    id
}

struct Twins {
    db: Race,
    policy: ExecutionRequestPolicy,
    roots: [Arc<DbRoot>; 2],
    step: u64,
    reports: [worth_relational::DerivedReport; 2],
}

impl Twins {
    fn new(schema: Schema) -> Self {
        let db = Race::new(schema);
        Self {
            roots: [db.genesis.clone(), db.genesis.clone()],
            step: 0,
            policy: parallel(),
            reports: Default::default(),
            db,
        }
    }

    fn commit<T: Eq + std::fmt::Debug>(&mut self, edit: impl Fn(&mut Tx) -> T) -> T {
        self.observed(edit, |_| {})
    }

    fn observed<T: Eq + std::fmt::Debug>(
        &mut self,
        edit: impl Fn(&mut Tx) -> T,
        before: impl Fn(usize),
    ) -> T {
        self.step += 1;
        let run = |at: usize, policy| {
            before(at);
            let mut tx = self.db.begin(&self.roots[at], self.step);
            let answer = edit(&mut tx);
            let mut prepared =
                Prepared::seal_tx(tx, None, None, policy, self.db.store.blobs(), &|| {
                    Ok(worth_value::Timestamp::UNIX_EPOCH)
                })
                .unwrap();
            let wire = prepared
                .delta()
                .cloned()
                .map(|d| LoggedDelta::prepare(d).unwrap().bytes().to_vec());
            let next = if wire.is_some() {
                self.db.publish(&self.roots[at], &prepared, self.step)
            } else {
                self.roots[at].clone()
            };
            (answer, next, wire, prepared.take_details())
        };
        let (a, left, serial, charges) = run(0, ExecutionRequestPolicy::Serial);
        let (b, right, concurrent, other) = run(1, self.policy);
        assert_eq!(a, b);
        self.reports = [charges.0, other.0];
        // Every logical counter and commit stage is invariant across worker counts.
        let logical = |d: worth_relational::DerivedReport| {
            (
                d.loaded_targets,
                d.evaluated,
                d.cut_off,
                d.verified,
                d.range_checks,
                d.phases,
            )
        };
        assert_eq!((logical(charges.0), charges.1), (logical(other.0), other.1));
        assert_eq!(serial, concurrent, "commit {}", self.step);
        assert_eq!(
            left.reference(MAIN).unwrap().head(),
            right.reference(MAIN).unwrap().head()
        );
        self.roots = [left, right];
        a
    }

    fn refusal(&self, edit: impl Fn(&mut Tx)) -> Error {
        let run = |root, policy| {
            let mut tx = self.db.begin(root, self.step + 1);
            edit(&mut tx);
            Prepared::seal_tx(tx, None, None, policy, self.db.store.blobs(), &|| {
                Ok(worth_value::Timestamp::UNIX_EPOCH)
            })
            .err()
            .expect("commit succeeded")
        };
        let failure = run(&self.roots[0], ExecutionRequestPolicy::Serial);
        assert_eq!(failure, run(&self.roots[1], self.policy));
        failure
    }

    fn answer(&self, id: EntityId) -> Value {
        self.db
            .begin(&self.roots[1], 100)
            .get(id, WINNER)
            .unwrap()
            .unwrap()[0]
            .clone()
    }
}

#[derive(Default)]
struct Counts {
    calls: [usize; 4],
    active: usize,
    peak: usize,
    wait_for: usize,
    first: Vec<u64>,
}

#[derive(Default)]
struct Overlap(Mutex<Counts>, Condvar);
impl Overlap {
    fn enter(&self, rank: u64) {
        let mut counts = self.0.lock().unwrap();
        let wait_for = counts.wait_for;
        if counts.first.len() < wait_for {
            counts.first.push(rank);
        }
        if let Some(n) = counts.calls.get_mut((rank - 1) as usize) {
            *n += 1;
        }
        counts.active += 1;
        counts.peak = counts.peak.max(counts.active);
        self.1.notify_all();
        if counts.peak < wait_for {
            counts = self
                .1
                .wait_timeout_while(counts, Duration::from_secs(10), |c| c.peak < wait_for)
                .unwrap()
                .0;
        }
        counts.active -= 1;
    }
}

#[derive(Clone, Copy)]
enum Probe {
    Spatial,
    Stab,
    Neighbor(bool),
    Prefix,
    NeedsHit,
    Child,
    History,
}

fn indexed_items(builder: SchemaBuilder) -> SchemaBuilder {
    let grid = AspectDecl::fields(GRID, ITEM, &[FieldPolicy::Open; 6]).projected_from(
        Box::new([POSITION]),
        Some((3, |value, _| {
            let Value::Int(x) = value else { return None };
            let x = f64::from(i32::try_from(*x).ok()?);
            Some(([x; 3], [x + 1.0; 3]))
        })),
    );
    let project = DerivedDecl::new(GRID, &[POSITION], |_, inputs| {
        let [Some([Value::Int(x)])] = inputs else {
            return Ok(DerivedOutput::Absent);
        };
        Ok(DerivedOutput::Inline(unit_cube(*x).1))
    });
    builder
        .aspect(AspectDecl::field(PARENT, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::field(POSITION, ITEM, FieldPolicy::Open))
        .aspect(AspectDecl::fields(SPAN, ITEM, &[FieldPolicy::Open; 2]))
        .relation(RelationDecl::new(VIA_ITEM, ITEM, TEAM).laws(&[
            GraphLaw::Cardinality {
                max_out: Some(1),
                max_in: None,
            },
            GraphLaw::SamePartition,
        ]))
        .policy(
            RebacPolicy::new()
                .inherit_through(RelationKind::new(VIA))
                .inherit_through(RelationKind::new(VIA_ITEM)),
        )
        .disclosed_with(ITEM, TEAM, VIA_ITEM)
        .aspect(grid)
        .derived(project)
        .index(IndexDecl::Spatial { aspect: GRID })
        .partition_index(GRID, PARENT)
        .index(IndexDecl::Ordered {
            aspect: POSITION,
            field: 0,
        })
        .partition_index(POSITION, PARENT)
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .partition_index(SPAN, PARENT)
}

fn items(probe: Probe, overlap: Arc<Overlap>) -> SchemaBuilder {
    projected_items(ranked(), probe, overlap)
}
fn projected_items(root: SchemaBuilder, probe: Probe, overlap: Arc<Overlap>) -> SchemaBuilder {
    let make = DerivedDecl::tracked(WINNER, move |reads, id| {
        let owner = reads.follow(id, OWNER, 0)?.unwrap();
        let score = reads.get(id, SCORE)?.unwrap();
        let [Value::Int(x)] = *score else { panic!() };
        let rank = reads.rank()?.unwrap();
        overlap.enter(rank);
        let count = match probe {
            Probe::Spatial | Probe::NeedsHit | Probe::History | Probe::Child => {
                let hits = reads.probe_owned(owner, GRID, unit_cube(x).0)?;
                if matches!(probe, Probe::NeedsHit) && rank > 1 && hits.is_empty() {
                    return Err(refused("missing predecessor"));
                }
                if matches!(probe, Probe::Child) {
                    for hit in &hits {
                        let child = reads.get(*hit, CHILD)?;
                        if child.as_deref() != Some(&[Value::UInt(1)]) {
                            return Err(refused("child not settled"));
                        }
                    }
                }
                hits.len()
            }
            Probe::Stab => reads
                .probe_owned(owner, SPAN, IndexQuery::Stab(Value::Int(x)))?
                .len(),
            Probe::Neighbor(before) => usize::from(
                reads
                    .probe_owned_first(owner, POSITION, neighbor(before))?
                    .is_some(),
            ),
            Probe::Prefix => reads.earlier()?.len(),
        };
        reads.emit(
            ITEM,
            InlineBytes::default(),
            vec![
                (PARENT, vec![Value::Entity(owner)]),
                (POSITION, vec![Value::Int(x)]),
                (SPAN, vec![Value::Int(x), Value::Int(x + 1)]),
            ],
        )?;
        if matches!(probe, Probe::History) {
            let key = InlineBytes::default();
            reads.emit_birth(
                ITEM,
                key.clone(),
                NAMES,
                InlineBytes::try_new(id.slot().to_le_bytes()).unwrap(),
            )?;
            for relation in [STRONG, WEAK] {
                reads.emit_link(
                    relation,
                    EmittedEndpoint::Live(id),
                    EmittedEndpoint::Local(key.clone()),
                )?;
            }
        }
        Ok(DerivedOutput::Inline(vec![Value::UInt(count as u64)]))
    });
    let (mut builder, mut make) = (root.table(ITEM), make);
    if matches!(probe, Probe::History) {
        builder = builder.naming(NamingScheme::new(NAMES));
        for (kind, rule) in [(STRONG, DeleteRule::Block), (WEAK, DeleteRule::Detach)] {
            builder = builder
                .relation(RelationDecl::new(kind, MEMBER, ITEM).laws(&[GraphLaw::OnDelete(rule)]));
            make = make.emits_link(kind);
        }
    }
    if matches!(probe, Probe::Child) {
        make = make.observes(Observed::Aspect(CHILD), Reach::EarlierRanks);
    }
    indexed_items(builder).derived(
        make.observes(Observed::Index(GRID), Reach::EarlierRanks)
            .emits(ITEM)
            .disclosed_emission(ITEM, PARENT)
            .ranked(RANK, OWNER)
            .reads_indexes(),
    )
}

#[test]
fn an_earlier_insertion_retries_only_dependent_probes() {
    for probe in [
        Probe::Spatial,
        Probe::Stab,
        Probe::Neighbor(true),
        Probe::Neighbor(false),
        Probe::Prefix,
        Probe::NeedsHit,
    ] {
        let count = Arc::new(Overlap::default());
        let mut twins = Twins::new(items(probe, count.clone()).build().unwrap());
        let ids = twins.commit(|tx| {
            let team = tx
                .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
                .unwrap();
            [1, 2].map(|rank| insert(tx, team, rank, 0))
        });
        assert_eq!(twins.answer(ids[0]), Value::UInt(0));
        assert_eq!(twins.answer(ids[1]), Value::UInt(1));
        // The authored rank projection was already complete before the
        // wave. Only probes of the newly emitted rows need a retry.
        let reader = if matches!(probe, Probe::Prefix) { 2 } else { 4 };
        assert_eq!(count.0.lock().unwrap().calls, [2, reader, 0, 0]);
    }
}

#[test]
fn topological_ranks_fill_missing_positions_and_write_only_changed_members() {
    const BEFORE: u32 = 78;
    let builder = || ranked().relation(RelationDecl::new(BEFORE, MEMBER, MEMBER));
    assert!(builder()
        .topological_rank(MEMBER, SCORE, VIA, &[BEFORE])
        .build()
        .is_err());
    assert!(builder()
        .topological_rank(MEMBER, RANK, VIA, &[VIA])
        .build()
        .is_err());
    assert!(builder()
        .topological_rank(MEMBER, RANK, VIA, &[BEFORE])
        .topological_rank(MEMBER, RANK, VIA, &[BEFORE])
        .build()
        .is_err());
    let schema = builder()
        .topological_rank(MEMBER, RANK, VIA, &[BEFORE])
        .build()
        .unwrap();
    let db = Race::new(schema);
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let first = insert(&mut tx, team, 0, 1);
    let last = insert(&mut tx, team, 1, 2);
    let missing = insert(&mut tx, team, 2, 3);
    tx.remove(missing, RANK).unwrap();
    tx.relate(BEFORE, first, missing).unwrap();
    tx.relate(BEFORE, missing, last).unwrap();
    let other = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let unrelated = insert(&mut tx, other, 100, 4);
    let work = unbounded(ExecutionRequestPolicy::Serial);
    tx.edit_draft().begin_stage();
    tx.stage(&work, |_| Ok(())).unwrap();
    let changed = tx.edit_draft().end_stage();
    let mut ranks: Vec<_> = changed
        .keys()
        .filter(|k| k.bundled() && k.aspect() == RANK)
        .map(|k| k.entity())
        .collect();
    ranks.sort();
    let mut expected = [missing, last];
    expected.sort();
    assert_eq!(ranks, expected);
    for (id, rank) in [(first, 0), (missing, 1), (last, 2), (unrelated, 100)] {
        assert_eq!(tx.get(id, RANK).unwrap(), Some(vec![Value::UInt(rank)]));
    }
    tx.edit_draft().begin_stage();
    tx.stage(&work, |_| Ok(())).unwrap();
    assert!(tx
        .edit_draft()
        .end_stage()
        .keys()
        .all(|k| !k.bundled() || k.aspect() != RANK));
}

#[test]
fn topological_rank_crossing_rewrites_only_the_displaced_sparse_pair() {
    const BEFORE: u32 = 78;
    let schema = ranked()
        .relation(RelationDecl::new(BEFORE, MEMBER, MEMBER))
        .topological_rank(MEMBER, RANK, VIA, &[BEFORE])
        .build()
        .unwrap();
    let db = Race::new(schema);
    let mut tx = db.begin(&db.genesis, 1);
    let team = tx
        .create_owner(TEAM, ScopeKey::__from_raw_storage(1))
        .unwrap();
    let ids @ [_, _, _, c, d] = [0, 10, 20, 30, 40].map(|rank| insert(&mut tx, team, rank, 1));
    tx.relate(BEFORE, d, c).unwrap();
    tx.edit_draft().begin_stage();
    tx.stage(&unbounded(ExecutionRequestPolicy::Serial), |_| Ok(()))
        .unwrap();
    let changed = tx.edit_draft().end_stage();
    let writes: std::collections::BTreeSet<_> = changed
        .keys()
        .filter(|k| k.bundled() && k.aspect() == RANK)
        .map(|k| k.entity())
        .collect();
    assert_eq!(writes, [c, d].into());
    for (id, rank) in ids.into_iter().zip([0, 10, 20, 40, 30]) {
        assert_eq!(tx.get(id, RANK).unwrap(), Some(vec![Value::UInt(rank)]));
    }
}

#[test]
fn topological_binding_refuses_independently_disclosed_edges_and_owners() {
    const OWNER_LINK: u32 = 77;
    const BEFORE: u32 = 78;
    let bind = |identified, to| {
        let relation = |kind, table| {
            let link = RelationDecl::new(kind, MEMBER, table);
            if kind == identified {
                link.identified_by(TAG)
            } else {
                link
            }
        };
        ranked()
            .table(ITEM)
            .aspect(AspectDecl::fields(TAG, ITEM, &[FieldPolicy::Open; 2]))
            .relation(relation(OWNER_LINK, TEAM))
            .relation(relation(BEFORE, MEMBER))
            .topological_rank(MEMBER, RANK, OWNER_LINK, &[BEFORE])
            .build()
            .map(drop)
            .map_err(|err| (to, err))
    };
    bind(0, "plain").unwrap();
    let results = [bind(BEFORE, "edge"), bind(OWNER_LINK, "owner")];
    assert!(results.iter().all(Result::is_err), "{results:?}");
}
