//! The same item appears twice in a view. Its children join both paths.
use super::paths::{Container, Inner, Members, Step};
use crate::suite::fixture::{config, grant, principal, EDITOR};
use std::sync::{Arc, Mutex};
use worth_query_decl::lowering::*;
use worth_query_decl::lowering::{PairDecl, WitnessedProducer};
use worth_query_decl::*;
use worth_query_host::{Draft, Error, GrantTarget, Home, Session};
use worth_query_open::{Below, RamDisk, RamMedia, Reached};
use worth_query_ops::OpsReadExt;
use worth_query_ops::UndecidedReason;

#[derive(WorthEntity)]
#[worth(name = "tree.root")]
pub struct Root {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
    #[worth(weak_ref = "replacement terminal")]
    pub substitute: Option<EntityRef<Container>>,
}

#[derive(WorthEntity)]
#[worth(name = "tree.child")]
pub struct Child {
    #[worth(weak_ref = "item whose children are listed")]
    pub owner: EntityRef<Container>,
    pub value: i64,
}

#[derive(WorthEntity)]
#[worth(name = "tree.view")]
pub struct View {
    #[worth(weak_ref = "root shown by this view")]
    pub root: EntityRef<Root>,
}

#[derive(WorthSettledRow)]
#[worth(name = "tree.path", key(root, owner), witnessed_by(path))]
pub struct Path {
    pub root: EntityRef<Root>,
    pub owner: EntityRef<Container>,
    pub offset: i64,
}

#[derive(WorthIndex)]
#[worth(name = "tree.paths", on = Path, ordered(owner))]
pub struct ByOwner;
#[derive(WorthIndex)]
#[worth(name = "tree.roots", on = Path, ordered(root))]
pub struct ByRoot;
#[derive(WorthIndex)]
#[worth(name = "tree.offsets", on = Path, ordered(offset))]
pub struct ByOffset;
#[derive(WorthIndex)]
#[worth(name = "tree.children", on = Child, ordered(owner))]
pub struct Children;
#[derive(WorthIndex)]
#[worth(name = "tree.views", on = View, ordered(root))]
pub struct Views;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "tree.unplaced")]
pub enum Unplaced {
    #[worth(say = "unknown offset")]
    UnknownOffset,
}

#[derive(WorthPathProducer)]
#[worth(name = "tree.place", refusal = Unplaced, root = Root, start = Root::CONTAINER, inward = Inner,
    steps = Members, row = Path, max_depth = 4, reads(Step::OFFSET, Root::SUBSTITUTE))]
pub struct Place;

#[derive(WorthSettledRow)]
#[worth(name = "tree.entry", key(path, child), witnessed_by(path, child))]
pub struct Entry {
    pub path: SettledRef<Path>,
    pub child: EntityRef<Child>,
    pub value: i64,
}

#[derive(WorthPairProducer)]
#[worth(name = "tree.list", left = ByOwner, right = Children, row = Entry,
    reads(Path::OFFSET, Child::VALUE))]
pub struct List;

#[derive(WorthSettledRow)]
#[worth(name = "tree.shown", key(view, path), witnessed_by(view, path))]
pub struct Shown {
    pub view: EntityRef<View>,
    pub path: SettledRef<Path>,
    pub offset: i64,
}

#[derive(WorthPairProducer)]
#[worth(name = "tree.show", left = Views, right = ByRoot, row = Shown, reads(Path::OFFSET))]
pub struct Show;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "tree.report", question = EntityRef<View>, output = Vec<i64>, reads(Shown::VIEW, Entry::PATH), memo = none)]
pub struct Report;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "tree.op")]
#[repr(u8)]
pub enum TreeOp {
    Seed = 1,
    SetStepOffset {
        step: EntityRef<Step>,
        offset: i64,
    } = 2,
    DeleteChild {
        child: EntityRef<Child>,
    } = 3,
    SetContainerSize {
        container: EntityRef<Container>,
        size: i64,
    } = 4,
    UnrelateInner {
        step: EntityRef<Step>,
        container: EntityRef<Container>,
    } = 5,
    InsertChild {
        scope_raw: Option<u64>,
        owner: EntityRef<Container>,
        value: i64,
    } = 6,
    SeedHiddenPrivate {
        scope_raw: u64,
        parent: EntityRef<Container>,
        owner: EntityRef<Container>,
    } = 7,
    SetChildValue {
        child: EntityRef<Child>,
        value: i64,
    } = 8,
    MoveContainerScope {
        container: EntityRef<Container>,
        scope_raw: u64,
    } = 9,
    MoveChildScope {
        child: EntityRef<Child>,
        scope_raw: u64,
    } = 10,
    InsertContainer {
        scope_raw: Option<u64>,
        size: i64,
    } = 11,
    DeleteContainer {
        container: EntityRef<Container>,
    } = 12,
    SeedSubstitutedView {
        target: EntityRef<Container>,
    } = 13,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.tree_out",version=1,life=owner)]
pub struct TreeOut {
    pub items: Option<Items>,
    pub containers: worth_query_decl::BoundedVec<EntityRef<Container>, 4096>,
    pub children: worth_query_decl::BoundedVec<EntityRef<Child>, 4096>,
    pub views: worth_query_decl::BoundedVec<EntityRef<View>, 4096>,
}

pub type Edit = EditTree;
#[worth_query_host::action(name = "tree.edit", writes(Container, Root, Step, Inner, Child, View))]
pub fn edit_tree(
    d: &mut Draft<'_, Tree, Edit>,
    ops: worth_query_decl::BoundedVec<TreeOp, 4096>,
) -> Result<TreeOut, Error> {
    let mut out = TreeOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            TreeOp::Seed => {
                let parent = d.insert(Container { size: 1 })?;
                let owner = d.insert(Container { size: 2 })?;
                let sibling = d.insert(Container { size: 3 })?;
                let root = d.insert(Root {
                    container: parent,
                    substitute: None,
                })?;
                let view = d.insert(View { root })?;
                let mut place = |offset| {
                    let step = d.insert(Step {
                        container: parent,
                        offset,
                        cost: 0,
                    })?;
                    d.relate::<Inner>(step, owner)?;
                    Ok::<_, Error>(step)
                };
                let paths = [place(10)?, place(20)?];
                let mut child = |value| d.insert(Child { owner, value });
                let children = [child(1)?, child(2)?];
                out.items = Some(Items {
                    view,
                    parent,
                    owner,
                    sibling,
                    paths,
                    children,
                });
            }
            TreeOp::SetStepOffset { step, offset } => d.set(step, Step::OFFSET, offset)?,
            TreeOp::DeleteChild { child } => d.delete(child)?,
            TreeOp::SetContainerSize { container, size } => {
                d.set(container, Container::SIZE, size)?
            }
            TreeOp::UnrelateInner { step, container } => d.unrelate::<Inner>(step, container)?,
            TreeOp::InsertChild {
                scope_raw,
                owner,
                value,
            } => {
                let row = Child { owner, value };
                let id = match scope_raw {
                    Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert(row)?,
                    None => d.insert(row)?,
                };
                out.children.try_push(id)?;
            }
            TreeOp::SeedHiddenPrivate {
                scope_raw,
                parent,
                owner,
            } => {
                let scope = ScopeKey::__from_raw_storage(scope_raw);
                let item = d.in_scope(scope).insert(Container { size: 4 })?;
                let step = d.insert(Step {
                    container: parent,
                    offset: -1,
                    cost: 0,
                })?;
                d.relate::<Inner>(step, item)?;
                let child = d.in_scope(scope).insert(Child { owner, value: 9 })?;
                out.containers.try_push(item)?;
                out.children.try_push(child)?;
            }
            TreeOp::SetChildValue { child, value } => d.set(child, Child::VALUE, value)?,
            TreeOp::MoveContainerScope {
                container,
                scope_raw,
            } => d.move_scope(container, ScopeKey::__from_raw_storage(scope_raw))?,
            TreeOp::MoveChildScope { child, scope_raw } => {
                d.move_scope(child, ScopeKey::__from_raw_storage(scope_raw))?
            }
            TreeOp::InsertContainer { scope_raw, size } => {
                let row = Container { size };
                let id = match scope_raw {
                    Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert(row)?,
                    None => d.insert(row)?,
                };
                out.containers.try_push(id)?;
            }
            TreeOp::DeleteContainer { container } => d.delete(container)?,
            TreeOp::SeedSubstitutedView { target } => {
                let container = d.insert(Container { size: 1 })?;
                let root = d.insert(Root {
                    container,
                    substitute: Some(target),
                })?;
                d.insert(Step {
                    container,
                    offset: 5,
                    cost: 0,
                })?;
                out.views.try_push(d.insert(View { root })?)?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Tree;
    name: "tree.program",

    declare: [List, Show, Members, ByOwner, ByRoot, ByOffset, Views, Children, Root, Container, Step, Child, View, Path, Entry, Shown, Edit, Place, Report, Inner],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_callback_field_cannot_decide_a_join() {
    const BAD: PairDecl = {
        let mut pair = List::PAIRS;
        pair.left = ByOffset::INDEX;
        pair
    };
    let parts = worth_query_decl::lowering::ProgramParts {
        pair_producers: &[BAD, Show::PAIRS],
        ..Tree::PARTS
    };
    let err = ProgramDecl::assemble(Tree::NAME, 1, &parts).unwrap_err();
    assert!(err.to_string().contains("while undecided"), "{err}");
}

#[derive(Default, Debug, PartialEq)]
struct Runs {
    paths: usize,
    views: usize,
    entries: Vec<(i64, i64)>,
}

fn open(disk: &RamDisk, runs: &Arc<Mutex<Runs>>) -> Home<Tree> {
    let (paths, views, entries) = (runs.clone(), runs.clone(), runs.clone());
    worth_query_open::HomeBuilder::<Tree>::new(RamMedia::new(disk), config())
        .bind_path_producer::<Place>(move |reads, at| {
            paths.lock().unwrap().paths += 1;
            let offset = reads.read_field(at.step, Step::OFFSET)?;
            if offset < 0 {
                return Err(Unplaced::UnknownOffset.into());
            }
            let below = reads
                .read_field(at.root, Root::SUBSTITUTE)?
                .map_or(Below::Stop, Below::Substituted);
            Ok(Some(Reached {
                row: PathOpen { offset },
                below,
            }))
        })
        .bind_pair_producer::<Show>(
            move |reads, _, path| {
                views.lock().unwrap().views += 1;
                Ok(Some(ShownOpen {
                    offset: reads.read_field(path, Path::OFFSET)?,
                }))
            },
            (),
        )
        .bind_pair_producer::<List>(
            move |reads, path, child| {
                let offset = reads.read_field(path, Path::OFFSET)?;
                let value = reads.read_field(child, Child::VALUE)?;
                entries.lock().unwrap().entries.push((offset, value));
                Ok(Some(EntryOpen {
                    value: offset + value,
                }))
            },
            (),
        )
        .bind_recipe::<Report>(|reads, view| {
            let mut values = vec![];
            for row in reads
                .pairs::<Show>(worth_query_ops::PairQuery::Left(*view))?
                .complete()
                .unwrap()
            {
                let path = row.1.decode()?.path;
                for entry in reads
                    .pairs::<List>(worth_query_ops::PairQuery::Left(path))?
                    .complete()
                    .unwrap()
                {
                    values.push(entry.1.decode()?.value);
                }
            }
            values.sort();
            Ok(values)
        })
        .open()
        .unwrap()
        .0
}

fn edit(s: &Session<Tree>, ops: Vec<TreeOp>) -> TreeOut {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="tree.items",version=1,life=owner)]
pub struct Items {
    view: EntityRef<View>,
    parent: EntityRef<Container>,
    owner: EntityRef<Container>,
    sibling: EntityRef<Container>,
    paths: [EntityRef<Step>; 2],
    children: [EntityRef<Child>; 2],
}

fn seed(s: &Session<Tree>) -> Items {
    edit(s, vec![TreeOp::Seed]).items.unwrap()
}

fn values(s: &Session<Tree>, view: EntityRef<View>) -> Vec<i64> {
    let pin = s.pin().unwrap();
    let mut values = vec![];
    for shown in pin
        .pairs::<Show>(worth_query_ops::PairQuery::Left(view))
        .unwrap()
        .complete()
        .unwrap()
    {
        let path = shown.1.decode().unwrap().path;
        for entry in pin
            .pairs::<List>(worth_query_ops::PairQuery::Left(path))
            .unwrap()
            .complete()
            .unwrap()
        {
            values.push(entry.1.decode().unwrap().value);
        }
    }
    values.sort();
    values
}

#[test]
fn only_changed_pairs_run_and_cold_open_reuses_every_row() {
    let disk = RamDisk::new();
    let runs = Arc::new(Mutex::new(Runs::default()));
    let take = || std::mem::take(&mut *runs.lock().unwrap());
    let home = open(&disk, &runs);
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let items = seed(&s);
    assert_eq!(values(&s, items.view), [11, 12, 21, 22]);
    assert_eq!(take().entries.len(), 4);
    edit(
        &s,
        vec![TreeOp::SetStepOffset {
            step: items.paths[0],
            offset: 30,
        }],
    );
    let mut moved = take();
    moved.entries.sort();
    assert_eq!(moved.entries, [(30, 1), (30, 2)]);
    assert_eq!((moved.paths, moved.views), (1, 1));
    assert_eq!(values(&s, items.view), [21, 22, 31, 32]);
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .pair_stats::<List>();
    edit(
        &s,
        vec![TreeOp::DeleteChild {
            child: items.children[0],
        }],
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .pair_stats::<List>()
            .retracted
            - before.retracted,
        2
    );
    assert_eq!(values(&s, items.view), [22, 32]);
    assert_eq!(take(), Runs::default());
    edit(
        &s,
        vec![TreeOp::SetContainerSize {
            container: items.sibling,
            size: 7,
        }],
    );
    assert_eq!(take(), Runs::default());
    drop(s);
    drop(home);
    let reopened = open(&disk, &runs);
    assert_eq!(
        values(&reopened.session(who).unwrap(), items.view),
        [22, 32]
    );
    assert_eq!(take(), Runs::default());
}

#[test]
fn missing_targets_stay_at_the_root_and_refusals_reach_only_matching_children() {
    let home = open(&RamDisk::new(), &Arc::default());
    let s = home.session(principal(&home, "writer", EDITOR)).unwrap();
    let items = seed(&s);
    edit(
        &s,
        vec![
            TreeOp::UnrelateInner {
                step: items.paths[0],
                container: items.owner,
            },
            TreeOp::SetStepOffset {
                step: items.paths[1],
                offset: -1,
            },
        ],
    );
    let other = edit(
        &s,
        vec![TreeOp::InsertChild {
            scope_raw: None,
            owner: items.sibling,
            value: 3,
        }],
    )
    .children[0];
    let pin = s.pin().unwrap();
    let (hits, gaps) = pin
        .pairs::<Show>(worth_query_ops::PairQuery::Left(items.view))
        .unwrap()
        .into_parts();
    assert!(hits.is_empty());
    let causes: Vec<_> = gaps.iter().filter(|g| g.producer == Place::NAME).collect();
    assert_eq!(causes.len(), 2);
    let cause = |step: EntityRef<Step>| {
        causes
            .iter()
            .find(|g| g.key.ends_with(&step.id().to_le_bytes()))
            .unwrap()
            .reason
            .clone()
    };
    assert_eq!(cause(items.paths[0]), UndecidedReason::MissingTerminal);
    assert_eq!(
        cause(items.paths[1]),
        UndecidedReason::Refused(
            worth_relational::Refusal::encode(&Unplaced::UnknownOffset).unwrap()
        )
    );
    for child in items.children {
        let (rows, gaps) = pin
            .pairs::<List>(worth_query_ops::PairQuery::Right(child))
            .unwrap()
            .into_parts();
        assert!(rows.is_empty());
        assert_eq!(gaps.len(), 2);
        assert!(gaps.iter().any(|g| g.reason == cause(items.paths[1])));
        assert!(gaps.iter().any(|g| g.reason == UndecidedReason::Input));
    }
    assert!(pin
        .pairs::<List>(worth_query_ops::PairQuery::Right(other))
        .unwrap()
        .complete()
        .unwrap()
        .is_empty());
}

mod disclosure;
