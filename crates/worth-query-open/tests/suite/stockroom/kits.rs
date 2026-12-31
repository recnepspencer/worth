//! Consumer journeys through the installed declarations, commit graph and memo writer.
use crate::suite::fixture::{budget, clock, config, grant, principal, HOME, OWNER, VIEWER};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::lowering::{FoldLaw, Reduced};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey, WorthAction,
    WorthBinaryValue, WorthEntity, WorthFold, WorthRelation, WorthSummary,
};
use worth_query_host::{
    Acted, Draft, Error, Frame, GrantTarget, HomeId, PinnedSnapshot, Run, Session, MAIN,
};
use worth_query_open::{
    CursorKey, DirectoryMode, HomeBuilder, HomeConfig, RamDisk, RamMedia, RecoveryLimits,
};
use worth_query_ops::CancellationSource;
use worth_query_ops::{BackupArchive, BackupRequest};
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt, PinnedSnapshotOpsExt};
use worth_value::GraphBreach;

#[derive(WorthEntity)]
#[worth(name = "kits.item")]
pub struct Item {
    pub tare: u64,
    pub note: u64,
    #[worth(sensitive)]
    pub tags: u32,
}

#[derive(WorthRelation)]
#[worth(name ="kits.line",from=Item,to=Item,acyclic,identifiable,cross_context)]
pub struct Line {
    pub quantity: u64,
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "kits.op")]
#[repr(u8)]
pub enum KitOp {
    InScope {
        scope: ScopeKey,
    } = 1,
    InsertItem {
        tare: u64,
        tags: u32,
    } = 2,
    SetItemTare {
        item: EntityRef<Item>,
        tare: u64,
    } = 3,
    SetItemNote {
        item: EntityRef<Item>,
        note: u64,
    } = 4,
    RelateLine {
        from: EntityRef<Item>,
        to: EntityRef<Item>,
        quantity: u64,
    } = 5,
    RelateByIdx {
        from_idx: u32,
        to_idx: u32,
        quantity: u64,
    } = 6,
    RelateLastToItem {
        to: EntityRef<Item>,
        quantity: u64,
    } = 7,
    SetLineQuantity {
        id: worth_query_decl::EntityId,
        quantity: u64,
    } = 8,
    RewireLine {
        id: worth_query_decl::EntityId,
        from: EntityRef<Item>,
        to: EntityRef<Item>,
    } = 9,
    BuildDeepDiamond = 10,
    InsertScopedChildren {
        root: EntityRef<Item>,
        count: u32,
        part_scope: ScopeKey,
        line_scope: ScopeKey,
        tare: u64,
        tags: u32,
    } = 11,
    InsertFiveTaggedPairs = 12,
}

#[derive(Debug, Default)]
pub struct KitOut {
    pub items: Vec<EntityRef<Item>>,
    pub lines: Vec<worth_query_decl::lowering::RelationId<Line>>,
}

#[derive(WorthAction)]
#[worth(name = "kits.edit", writes(Item, Line))]
pub struct Edit {
    pub ops: worth_query_decl::BoundedVec<KitOp, 4096>,
}

impl Edit {
    pub fn ops(ops: impl Into<Vec<KitOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Edit
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Item>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Relation, Line>,
{
    type Output = KitOut;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        let mut out = KitOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                KitOp::InScope { scope } => {
                    d.in_scope(scope);
                }
                KitOp::InsertItem { tare, tags } => {
                    out.items.push(d.insert(item(tare, tags))?);
                }
                KitOp::SetItemTare { item, tare } => d.set(item, Item::TARE, tare)?,
                KitOp::SetItemNote { item, note } => d.set(item, Item::NOTE, note)?,
                KitOp::RelateLine { from, to, quantity } => {
                    out.lines
                        .push(d.relate_identified(from, to, Line { quantity })?);
                }
                KitOp::RelateByIdx {
                    from_idx,
                    to_idx,
                    quantity,
                } => {
                    let from = out.items[from_idx as usize];
                    let to = out.items[to_idx as usize];
                    out.lines
                        .push(d.relate_identified(from, to, Line { quantity })?);
                }
                KitOp::RelateLastToItem { to, quantity } => {
                    let from = *out.items.last().unwrap();
                    out.lines
                        .push(d.relate_identified(from, to, Line { quantity })?);
                }
                KitOp::SetLineQuantity { id, quantity } => {
                    let edge = worth_query_decl::lowering::RelationId::<Line>::new(id)?;
                    d.set_payload(edge, Line::QUANTITY, quantity)?;
                }
                KitOp::RewireLine { id, from, to } => {
                    let edge = worth_query_decl::lowering::RelationId::<Line>::new(id)?;
                    d.rewire(edge, from, to)?;
                }
                KitOp::BuildDeepDiamond => {
                    let root = d.insert(item(0, 0))?;
                    let mut head = root;
                    for _ in 0..60 {
                        let child = d.insert(item(0, 0))?;
                        d.relate_identified(head, child, Line { quantity: 1 })?;
                        head = child;
                    }
                    let left = d.insert(item(0, 0))?;
                    let right = d.insert(item(0, 0))?;
                    let leaf = d.insert(item(1, 4))?;
                    for (a, b, quantity) in [
                        (head, left, 2),
                        (head, right, 3),
                        (left, leaf, 5),
                        (right, leaf, 7),
                    ] {
                        d.relate_identified(a, b, Line { quantity })?;
                    }
                    out.items.push(root);
                    out.items.push(leaf);
                }
                KitOp::InsertScopedChildren {
                    root,
                    count,
                    part_scope,
                    line_scope,
                    tare,
                    tags,
                } => {
                    for _ in 0..count {
                        let part = d.in_scope(part_scope).insert(item(tare, tags))?;
                        d.in_scope(line_scope).relate_identified(
                            root,
                            part,
                            Line { quantity: 1 },
                        )?;
                        out.items.push(part);
                    }
                }
                KitOp::InsertFiveTaggedPairs => {
                    for bits in [u32::MAX, u32::MAX, u32::MAX, u32::MAX, 1] {
                        let root = d.insert(item(1, 0))?;
                        let child = d.insert(item(2, bits))?;
                        d.relate_identified(root, child, Line { quantity: 3 })?;
                        out.items.push(root);
                    }
                }
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "kits.grams")]
pub struct Grams(pub(super) u64);
impl WorthSummary for Grams {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self(0)
    }
    fn combine(&self, r: &Self) -> Self {
        Self(self.0.saturating_add(r.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(0), Self(1), Self(u64::MAX)]
    }
}

#[derive(WorthFold)]
#[worth(name ="kits.mass",along=Line,node(Item::TARE),edge(Line::QUANTITY),summary=Grams)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(n: MassNode) -> Grams {
        Grams(n.tare)
    }
    fn edge(line: MassEdge, c: &Grams) -> Grams {
        Grams(line.quantity.saturating_mul(c.0))
    }
}
#[derive(WorthFold)]
#[worth(name ="kits.shipping",along=Line,node(Item::TARE),edge(Line::QUANTITY),summary=Grams,withheld_targets="incomplete weights cannot be booked")]
pub struct Shipping;
impl FoldLaw for Shipping {
    fn node(n: ShippingNode) -> Grams {
        Grams(n.tare)
    }
    fn edge(line: ShippingEdge, c: &Grams) -> Grams {
        Grams(line.quantity.saturating_mul(c.0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "kits.word")]
pub struct Word {
    own: u32,
    inherited: u32,
}
impl WorthSummary for Word {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self {
            own: 0,
            inherited: 0,
        }
    }
    fn combine(&self, r: &Self) -> Self {
        Self {
            own: self.own | r.own,
            inherited: self.inherited | r.inherited,
        }
    }
    fn samples() -> Vec<Self> {
        vec![
            Self::empty(),
            Self {
                own: 1,
                inherited: 2,
            },
            Self {
                own: u32::MAX,
                inherited: 0,
            },
        ]
    }
}

#[derive(WorthFold)]
#[worth(name ="kits.policy",along=Line,node(Item::TAGS),summary=Word,custom_law,releases="carriers need the hazard flags of sealed components")]
pub struct Policy;
impl FoldLaw for Policy {
    fn node(n: PolicyNode) -> Word {
        Word {
            own: n.tags,
            inherited: 0,
        }
    }
    fn edge(_: PolicyEdge, c: &Word) -> Word {
        Word {
            own: 0,
            inherited: c.own | c.inherited,
        }
    }
}

/// Reads a sensitive field on the reader's own rights.
#[derive(WorthFold)]
#[worth(name ="kits.flags",along=Line,node(Item::TAGS),summary=Word,custom_law)]
pub struct Flags;
impl FoldLaw for Flags {
    fn node(n: FlagsNode) -> Word {
        Word {
            own: n.tags,
            inherited: 0,
        }
    }
}

worth_program! {
    pub struct Kits;
    name:"kits.world",

    declare: [Item, Edit, Mass,Shipping,Flags,Policy, Line],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn item(tare: u64, tags: u32) -> Item {
    Item {
        tare,
        note: 0,
        tags,
    }
}
fn builder(disk: &RamDisk) -> HomeBuilder<Kits> {
    worth_query_open::HomeBuilder::<Kits>::new(RamMedia::new(disk), config())
        .bind_released_fold::<Policy>()
}
fn edit(s: &Session<Kits>, ops: impl Into<Vec<KitOp>>) -> KitOut {
    s.act(Run::fresh(Edit::ops(ops)))
        .and_then(Acted::executed)
        .unwrap()
        .0
}
fn mass(s: &Session<Kits>, root: EntityRef<Item>) -> Reduced<Grams> {
    let pin = s.pin().unwrap();
    run(&pin, |w| w.fold::<Mass>(root))
}
fn run<T>(
    pin: &PinnedSnapshot<Kits>,
    read: impl FnOnce(&worth_query_ops::JobContext<'_, Kits>) -> Result<T, Error>,
) -> T {
    pin.compute_job(budget(100000, 10000000), CancellationSource::new().token())
        .unwrap()
        .run(|job| read(job))
        .unwrap()
        .0
}

#[test]
fn deep_diamond_defers_publication_until_all_work_succeeds_and_reuses_cold_answers() {
    let disk = RamDisk::new();
    let (who, root, leaf) = {
        let home = builder(&disk).open().unwrap().0;
        let who = principal(&home, "builder", OWNER);
        let session = home.session(who).unwrap();
        let seeded = edit(&session, [KitOp::BuildDeepDiamond]);
        let (root, leaf) = (seeded.items[0], seeded.items[1]);
        let pin = session.pin().unwrap();
        let writer = worth_query_ops::OpsHome::new(&home).memo_writer();
        let stop = CancellationSource::new();
        let job = pin
            .compute_job(budget(191, 10000000), stop.token())
            .unwrap();
        let error = job
            .run(|j| writer.persist_fold::<Mass>(j, root))
            .unwrap_err();
        assert_eq!(
            error.interruption(),
            Some(worth_query_host::Interruption::BudgetExceeded)
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
        stop.cancel();
        assert_eq!(
            job.run(|j| writer.persist_fold::<Mass>(j, root))
                .unwrap_err()
                .interruption(),
            Some(worth_query_host::Interruption::Cancelled)
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .resident,
            0
        );
        let before = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
        assert_eq!(
            run(&pin, |w| writer.persist_fold::<Mass>(w, root)),
            Reduced::Complete(Grams(31))
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .memo_stats()
                .unwrap()
                .misses
                - before.misses,
            64
        );
        assert_eq!(
            pin.released_fold::<Policy>(root).unwrap(),
            Some(Word {
                own: 0,
                inherited: 4
            })
        );
        drop((job, pin, session));
        // Saves reach the disk by the close. A crash before it only recomputes.
        home.close().unwrap();
        (who, root, leaf)
    };
    disk.crash();
    let home = builder(&disk).open().unwrap().0;
    let session = home.session(who).unwrap();
    let pin = session.pin().unwrap();
    let mut answers = vec![31];
    let mut refold = || {
        let Reduced::Complete(Grams(total)) = mass(&session, root) else {
            panic!()
        };
        answers.push(total);
    };
    refold();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .misses,
        0
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits,
        64
    );
    assert_eq!(
        pin.released_fold::<Policy>(root)
            .unwrap()
            .unwrap()
            .inherited,
        4
    );
    edit(
        &session,
        [KitOp::SetItemNote {
            item: leaf,
            note: 9,
        }],
    );
    let next = session.pin().unwrap();
    assert_eq!(
        run(&next, |w| w.fold::<Mass>(root)),
        Reduced::Complete(Grams(31))
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .misses,
        0
    );
    edit(
        &session,
        [KitOp::SetItemTare {
            item: leaf,
            tare: 2,
        }],
    );
    refold();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .misses,
        64
    );
    edit(
        &session,
        [KitOp::SetItemTare {
            item: leaf,
            tare: 0,
        }],
    );
    refold();
    let model = include_str!("../../../../../proofs/lean/relational/RelationFold.lean");
    assert!(
        model.contains(&format!("def fold_vector : List Nat := {answers:?}")),
        "{answers:?}"
    );
}

#[test]
fn hidden_targets_only_change_declared_answers_and_public_wakes() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let editor = home.session(principal(&home, "editor", OWNER)).unwrap();
    let reader = home.session(principal(&home, "customer", VIEWER)).unwrap();
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("supplier", editor.principal()),
        OWNER,
        GrantTarget::Scope(private),
    );
    let root = edit(&editor, [KitOp::InsertItem { tare: 7, tags: 0 }]).items[0];
    let mut watch = reader.live_released::<Policy>(root).unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    watch
        .notifications()
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let mut shipping = reader.live_fold::<Shipping>(root).unwrap();
    let p = reader.pin().unwrap();
    assert_eq!(
        run(&p, |w| watch.poll(w.work())),
        Frame::Reset(Some(Word::empty()))
    );
    assert_eq!(
        run(&p, |w| shipping.poll(w.work())),
        Frame::Reset(Reduced::Complete(Grams(7)))
    );
    for count in [1_u32, 2] {
        let hidden = *edit(
            &editor,
            [KitOp::InsertScopedChildren {
                root,
                count,
                part_scope: private,
                line_scope: ScopeKey::DEFAULT,
                tare: 91,
                tags: 8,
            }],
        )
        .items
        .last()
        .unwrap();
        let pin = reader.pin().unwrap();
        assert_eq!(pin.released_fold::<Policy>(hidden).unwrap(), None);
        assert_eq!(
            run(&pin, |w| w.fold::<Mass>(root)),
            Reduced::Complete(Grams(7))
        );
        assert_eq!(
            run(&pin, |w| w.fold::<Shipping>(root)),
            Reduced::Undisclosed
        );
        let expected = Word {
            own: 0,
            inherited: 8,
        };
        assert_eq!(pin.released_fold::<Policy>(root).unwrap(), Some(expected));
        assert_eq!(
            run(&pin, |w| watch.poll(w.work())),
            if count == 1 {
                Frame::Delta(Some(expected))
            } else {
                Frame::Quiet
            }
        );
        assert_eq!(
            run(&pin, |w| shipping.poll(w.work())),
            if count == 1 {
                Frame::Delta(Reduced::Undisclosed)
            } else {
                Frame::Quiet
            }
        );
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
    }
}

mod disclosure;
