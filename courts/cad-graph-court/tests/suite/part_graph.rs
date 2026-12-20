//! A parts graph: parts linked to parts, named under four naming schemes,
//! some in a scope the reader cannot see, and labels whose one derived
//! output a counted producer computes from whatever the court chooses.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use cad_graph_court::{clock, config, reader, Class, READER};
use worth_authz::{
    Ability, AbilityId, FieldPolicy, Grant, GrantTarget, RebacPolicy, RelationKind, Rights,
};
use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, Birth, DerivedDecl, DerivedOutput, DerivedReads, EntityName, Error, NameSpec,
    NamingScheme, RelationDecl, Schema, Tx, Unproduced, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ContinuityRule, DeleteRule, GraphLaw};
use worth_value::{ManualClock, Value};

pub(super) const PART: TableId = TableId::new(60);
pub(super) const LABEL: TableId = TableId::new(61);
/// People, who may author parts.
pub(super) const PERSON: TableId = TableId::new(62);
/// The assembly of one cluster: its parts and labels are disclosed with it.
const ASSEMBLY: TableId = TableId::new(63);
pub(super) const PARTS_IN: Class = Class {
    child: PART,
    owner: ASSEMBLY,
    via: 62,
};
pub(super) const LABELS_IN: Class = Class {
    child: LABEL,
    owner: ASSEMBLY,
    via: 63,
};
/// A part's one open field.
pub(super) const SHAPE: SchemaAspectId = SchemaAspectId::new(60);
/// The part a label is about.
pub(super) const ROOT: SchemaAspectId = SchemaAspectId::new(61);
/// The label's derived output.
pub(super) const SHOWN: SchemaAspectId = SchemaAspectId::new(62);
/// A part's box `[min x, y, z, max x, y, z]`.
pub(super) const BOX: SchemaAspectId = SchemaAspectId::new(63);
/// Part -> part.
pub(super) const LINK: u32 = 60;
/// Part -> its author, who may not write it.
pub(super) const AUTHORED: u32 = 61;
/// The ability a program transition needs.
pub(super) const TRANSITION: Ability = Ability::Custom(AbilityId::named("cad.parts", "transition"));
/// The scope `cad_graph_court::reader` sees.
pub(super) const SEEN: ScopeKey = cad_graph_court::SCOPE;
/// A scope only `ADMIN` sees.
pub(super) const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);
/// The cluster of the assembly of each scope's parts.
pub(super) const fn cluster_of(scope: ScopeKey) -> u64 {
    match scope.get() {
        2 => 2,
        _ => 0,
    }
}
/// Parts: split into discriminators 0, 1 and 2.
pub(super) const PARTS: u32 = 1;
/// Group schemes, one per continuity rule.
pub(super) const ANCHORED: u32 = 2;
pub(super) const BOUNDED: u32 = 3;
pub(super) const ROLED: u32 = 4;
/// Reads both scopes.
pub(super) const ADMIN: EntityId = EntityId::new(TableId::new(95), 1, 0);

pub(super) type Calls = Arc<AtomicUsize>;

/// What a label shows, computed from the label entity.
pub(super) type Show =
    Arc<dyn Fn(&mut DerivedReads<'_, '_>, EntityId) -> Result<i64, Unproduced> + Send + Sync>;

/// The parts schema; `show` computes each label's `SHOWN`, counted.
pub(super) fn schema(calls: &Calls, show: Show) -> Schema {
    let open = [FieldPolicy::Open];
    let calls = calls.clone();
    let schema = Schema::builder()
        .table(PART)
        .table(LABEL)
        .table(PERSON)
        .table(ASSEMBLY)
        .aspect(AspectDecl::fields(SHAPE, PART, &open))
        .aspect(AspectDecl::fields(BOX, PART, &[FieldPolicy::Open; 6]))
        .aspect(AspectDecl::fields(ROOT, LABEL, &open))
        .aspect(AspectDecl::fields(SHOWN, LABEL, &open))
        .relation(RelationDecl::new(LINK, PART, PART).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::OnDelete(DeleteRule::Detach),
            GraphLaw::CrossContext,
        ]))
        .relation(
            RelationDecl::new(AUTHORED, PART, PERSON)
                .laws(&[GraphLaw::NoSelfEdge, GraphLaw::OnDelete(DeleteRule::Detach)]),
        )
        .policy(
            LABELS_IN.inherited(
                PARTS_IN.inherited(
                    RebacPolicy::new()
                        .with_abilities(Rights::NONE.with(TRANSITION))
                        .deny_on_relation(
                            RelationKind::new(AUTHORED),
                            Rights::of(&[Ability::Write]),
                        ),
                ),
            ),
        );
    LABELS_IN
        .declare(PARTS_IN.declare(schema))
        .program_transitions(TRANSITION)
        .naming(NamingScheme::new(PARTS).split_into(&[0, 1, 2]))
        .naming(NamingScheme::new(ANCHORED).continuity(ContinuityRule::Anchor))
        .naming(NamingScheme::new(BOUNDED).continuity(ContinuityRule::Boundary))
        .naming(NamingScheme::new(ROLED).continuity(ContinuityRule::ProducerRole))
        .derived(DerivedDecl::tracked(SHOWN, move |reads, label| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(DerivedOutput::Inline(vec![Value::Int(show(reads, label)?)]))
        }))
        .build()
        .expect("the parts schema is valid")
}

/// A label that shows nothing.
pub(super) fn blank() -> Show {
    Arc::new(|_, _| Ok(0))
}

pub(super) struct Parts {
    pub(super) disk: RamDisk,
    pub(super) clock: Arc<ManualClock>,
    pub(super) calls: Calls,
    pub(super) show: Show,
    pub(super) home: Home,
}

impl Parts {
    /// A fresh parts home: `READER` reads `SEEN`, `ADMIN` reads both.
    pub(super) fn new(show: Show) -> Self {
        let (disk, clock, calls) = (RamDisk::new(), clock(), Calls::default());
        let home = open(&disk, &clock, &calls, &show);
        home.act(MAIN, |tx| {
            reader(tx)?;
            tx.set_principal(ADMIN, true)?;
            for (slot, scope) in [(1, SEEN), (2, HIDDEN)] {
                tx.insert(
                    PARTS_IN.owner_of(cluster_of(scope)),
                    cluster_of(scope),
                    scope,
                )?;
                tx.grant(&Grant::allow(
                    EntityId::new(TableId::new(94), slot, 0),
                    ADMIN,
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Scope(scope),
                ))?;
            }
            Ok(())
        })
        .unwrap();
        Self {
            disk,
            clock,
            calls,
            show,
            home,
        }
    }

    /// Power loss, then a reopen of the same disk.
    pub(super) fn crash_and_reopen(self) -> Self {
        self.disk.crash();
        drop(self.home);
        let home = open(&self.disk, &self.clock, &self.calls, &self.show);
        Self { home, ..self }
    }

    pub(super) fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Commits `action` on `MAIN` and answers what it answered.
    pub(super) fn act<R>(&self, action: impl FnOnce(&mut Tx) -> Result<R, Error>) -> R {
        self.home.act(MAIN, action).expect("the act commits").0
    }

    /// Commits `count` parts in `SEEN`.
    pub(super) fn parts(&self, count: usize) -> Vec<EntityId> {
        self.act(|tx| (0..count).map(|_| part(tx, SEEN)).collect())
    }

    /// Commits a label about `root`, in the assembly of `SEEN` parts.
    pub(super) fn label(&self, root: EntityId) -> EntityId {
        self.label_in(root, cluster_of(SEEN))
    }

    /// Commits a label about `root` in the assembly of `cluster`.
    pub(super) fn label_in(&self, root: EntityId, cluster: u64) -> EntityId {
        self.act(|tx| {
            let label = LABELS_IN.create(tx, cluster, SEEN)?;
            tx.put(label, ROOT, vec![Value::Entity(root)])?;
            Ok(label)
        })
    }

    /// The label's `SHOWN`, as `READER` reads it.
    pub(super) fn shown(&self, label: EntityId) -> i64 {
        let row = self
            .home
            .view(MAIN, READER, None)
            .unwrap()
            .get(label, SHOWN);
        match row.unwrap().as_ref().map(|row| row.fields()[0].value()) {
            Some(Some(Value::Int(shown))) => *shown,
            _ => i64::MIN,
        }
    }
}

fn open(disk: &RamDisk, clock: &Arc<ManualClock>, calls: &Calls, show: &Show) -> Home {
    Home::open(
        RamMedia::new(disk),
        schema(calls, show.clone()),
        config(clock),
    )
    .expect("the parts home opens")
    .0
}

/// A part in `scope`, in the assembly of its scope.
pub(super) fn part(tx: &mut Tx, scope: ScopeKey) -> Result<EntityId, Error> {
    let part = PARTS_IN.create(tx, cluster_of(scope), scope)?;
    tx.put(part, SHAPE, vec![Value::Int(1)])?;
    Ok(part)
}

/// The part label `label` is about.
pub(super) fn root_of(
    reads: &mut DerivedReads<'_, '_>,
    label: EntityId,
) -> Result<EntityId, Unproduced> {
    reads
        .follow(label, ROOT, 0)?
        .ok_or_else(|| Unproduced::refused("a label names its root"))
}

/// A part in `SEEN` named by `spec`, in the assembly of its scope.
pub(super) fn named_part(
    tx: &mut Tx,
    spec: &NameSpec,
) -> Result<(EntityId, EntityName, Birth), Error> {
    let named = tx.create_named(PART, cluster_of(SEEN), SEEN, spec)?;
    PARTS_IN.adopt(tx, named.0, cluster_of(SEEN), SEEN)?;
    Ok(named)
}
