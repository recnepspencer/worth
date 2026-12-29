//! An identified link is a row of its own. Deleting either end deletes
//! that row, so keeping an end against its delete keeps the row, its
//! fields and its name, and every name the delete retired with it.

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights};
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    cluster_of, directory_key, AspectDecl, DurabilityPolicy, EntityName, Error, NameSpec,
    NamingBatch, NamingScheme, OfRelation, RelationDecl, RelationEdge, RelationName, Resolutions,
    Schema, Side, MAIN,
};
use worth_store::RamDisk;
use worth_value::{DeleteRule, GraphLaw, Value};

use super::fixture::unbounded_work;
use super::fixture::{
    admit, as_actor, clock, open, principal, text, ACTOR, LABEL, LINK, NAMES, NODE, OTHER, SCOPE,
};
use super::moved_entities::{keeping, resolving, ELSEWHERE};

/// `[from: Entity, to: Entity]` of a link's row.
const ENDS: SchemaAspectId = SchemaAspectId::new(2);
/// `[note: Text]` of a link's row.
const NOTED: SchemaAspectId = SchemaAspectId::new(3);
/// Where every link's row lives.
const LINKS: ScopeKey = ScopeKey::__from_raw_storage(3);
/// The middle node sits between the two tables a link's row may be of, so
/// a merge meets the row before its ends in one and after them in the other.
const ROW_TABLES: [TableId; 2] = [TableId::new(0), OTHER];

/// What the one branch does to the node the other deletes.
#[derive(Clone, Copy, Debug)]
enum Change {
    Moves,
    Edits,
}

struct World {
    home: Home,
    fork: BranchId,
    /// `first -> node -> last`.
    nodes: [EntityId; 3],
    /// The rows of the two links, in order.
    rows: [EntityId; 2],
    names: (EntityName, EntityName, RelationName),
}

fn linking(row_table: TableId) -> Home {
    let laws = [
        GraphLaw::CrossContext,
        GraphLaw::OnDelete(DeleteRule::Detach),
    ];
    let open_fields = [FieldPolicy::Open, FieldPolicy::Open];
    let schema = Schema::builder()
        .table(NODE)
        .table(row_table)
        .naming(NamingScheme::new(NAMES))
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(ENDS, row_table, &open_fields))
        .aspect(AspectDecl::fields(NOTED, row_table, &[FieldPolicy::Open]))
        .relation(
            RelationDecl::new(LINK, NODE, NODE)
                .laws(&laws)
                .identified_by(ENDS),
        )
        .policy(RebacPolicy::new())
        .build()
        .unwrap();
    open(&RamDisk::new(), schema, &clock())
}

impl World {
    /// The links on `MAIN`; the middle node, its first link's row and its
    /// last link are named. Then a fork of it.
    fn new(row_table: TableId) -> Self {
        let home = linking(row_table);
        let ((nodes, rows, names), _) = home
            .act(MAIN, |tx| {
                let mut node = |name| {
                    let node = tx.create(NODE, cluster_of(SCOPE), SCOPE)?;
                    tx.put(node, LABEL, vec![text(name)])?;
                    Ok::<_, Error>(node)
                };
                let nodes = [node("first")?, node("middle")?, node("last")?];
                let mut link = |from, to, note| {
                    let row = tx.create(row_table, cluster_of(LINKS), LINKS)?;
                    tx.put(row, ENDS, vec![Value::Entity(from), Value::Entity(to)])?;
                    tx.put(row, NOTED, vec![text(note)])?;
                    Ok::<_, Error>(row)
                };
                let rows = [
                    link(nodes[0], nodes[1], "into")?,
                    link(nodes[1], nodes[2], "out")?,
                ];
                let node_name = tx.name_entity(nodes[1], &NameSpec::new(NAMES, b"node"))?.0;
                let row_name = tx.name_entity(rows[0], &NameSpec::new(NAMES, b"row"))?.0;
                let mut batch = NamingBatch::<OfRelation>::new();
                batch.birth(
                    RelationEdge::new(LINK, nodes[1], nodes[2]),
                    NameSpec::new(NAMES, b"edge"),
                );
                let edge_name = tx.name(&batch)?[0][0];
                Ok((nodes, rows, (node_name, row_name, edge_name)))
            })
            .unwrap();
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        Self {
            home,
            fork,
            nodes,
            rows,
            names,
        }
    }

    /// `changer` changes the middle node and the other branch deletes it.
    fn diverge(&self, changer: Side, change: Change) {
        let (changes, deletes) = self.branches(changer);
        let node = self.nodes[1];
        let changed = match change {
            Change::Moves => self.home.act(changes, |tx| tx.move_scope(node, ELSEWHERE)),
            Change::Edits => self
                .home
                .act(changes, |tx| tx.put(node, LABEL, vec![text("edited")])),
        };
        changed.unwrap();
        self.home.act(deletes, |tx| tx.delete(node)).unwrap();
    }

    /// The branch on `side`, then the other one.
    fn branches(&self, side: Side) -> (BranchId, BranchId) {
        match side {
            Side::Target => (MAIN, self.fork),
            Side::Source => (self.fork, MAIN),
        }
    }

    fn merge(&self, resolutions: Resolutions) {
        let options = MergeOptions {
            resolutions,
            ..MergeOptions::default()
        };
        self.home
            .merge_branch(MAIN, self.fork, &options, None)
            .unwrap();
    }

    /// Lets the actor merge the fork into `MAIN`.
    fn let_merge(&self) {
        let grants = [
            (Ability::Merge, GrantTarget::Branch(MAIN)),
            (Ability::Enter, GrantTarget::Branch(self.fork)),
        ];
        self.home
            .act(MAIN, |tx| {
                for (slot, (ability, target)) in (1..).zip(grants) {
                    let id = EntityId::new(TableId::new(96), slot, 0);
                    let rights = Rights::of(&[ability]);
                    tx.grant(&Grant::allow(id, principal(ACTOR), rights, target))?;
                }
                Ok(())
            })
            .unwrap();
    }

    /// Everything of the links `MAIN` holds.
    fn held(&self) -> Held {
        let mut tx = self.home.begin(MAIN, None).unwrap();
        let placed = tx.scope_of(self.nodes[1]).unwrap();
        let links = [
            (self.nodes[0], self.nodes[1]),
            (self.nodes[1], self.nodes[2]),
        ]
        .map(|(from, to)| {
            let there = tx.scope_of(from).unwrap().is_some();
            there && tx.targets(LINK, from).unwrap().contains(&to)
        });
        let rows = self.rows.map(|row| {
            let scope = tx.scope_of(row).unwrap()?;
            let ends = tx.get(row, ENDS).unwrap().unwrap();
            Some((scope, ends, tx.get(row, NOTED).unwrap().unwrap()))
        });
        let named = [
            tx.lineage(self.names.0).unwrap().is_live(),
            tx.lineage(self.names.1).unwrap().is_live(),
            tx.lineage(self.names.2).unwrap().is_live(),
        ];
        Held {
            placed,
            links,
            rows,
            named,
        }
    }

    /// What `MAIN` holds when the middle node is kept in `scope` whole.
    fn whole(&self, scope: ScopeKey) -> Held {
        let [first, node, last] = self.nodes.map(Value::Entity);
        Held {
            placed: Some(scope),
            links: [true; 2],
            rows: [
                Some((LINKS, vec![first, node.clone()], vec![text("into")])),
                Some((LINKS, vec![node, last], vec![text("out")])),
            ],
            named: [true; 3],
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
struct Held {
    placed: Option<ScopeKey>,
    links: [bool; 2],
    rows: [Option<(ScopeKey, Vec<Value>, Vec<Value>)>; 2],
    /// Whether the node's, the first row's and the last link's names live.
    named: [bool; 3],
}

const NOTHING: Held = Held {
    placed: None,
    links: [false; 2],
    rows: [None, None],
    named: [false; 3],
};

#[test]
fn a_kept_entity_keeps_its_identified_links_their_rows_and_their_names() {
    for row_table in ROW_TABLES {
        for changer in [Side::Target, Side::Source] {
            for (change, scope) in [(Change::Moves, ELSEWHERE), (Change::Edits, SCOPE)] {
                for kept in [Side::Target, Side::Source] {
                    let world = World::new(row_table);
                    world.diverge(changer, change);
                    world.merge(keeping(&world.home, world.fork, kept));
                    let expected = match kept == changer {
                        true => world.whole(scope),
                        false => NOTHING,
                    };
                    let case = (row_table, changer, change, kept);
                    assert_eq!(world.held(), expected, "{case:?}");
                }
            }
        }
    }
}

/// A link comes back only between two entities the merge keeps.
#[test]
fn a_link_between_two_deleted_ends_returns_only_with_both() {
    for row_table in ROW_TABLES {
        for changer in [Side::Target, Side::Source] {
            for both in [true, false] {
                let world = World::new(row_table);
                let [first, node, _] = world.nodes;
                let (changes, deletes) = world.branches(changer);
                world
                    .home
                    .act(changes, |tx| {
                        tx.move_scope(first, ELSEWHERE)?;
                        tx.move_scope(node, ELSEWHERE)
                    })
                    .unwrap();
                world
                    .home
                    .act(deletes, |tx| {
                        tx.delete(first)?;
                        tx.delete(node)
                    })
                    .unwrap();
                let gone = match changer {
                    Side::Target => Side::Source,
                    Side::Source => Side::Target,
                };
                let resolutions = resolving(&world.home, world.fork, |conflict| {
                    match conflict.entity() == first && !both {
                        true => gone,
                        false => changer,
                    }
                });
                world.merge(resolutions);
                let mut expected = world.whole(ELSEWHERE);
                if !both {
                    expected.links[0] = false;
                    expected.rows[0] = None;
                    expected.named[1] = false;
                }
                assert_eq!(world.held(), expected, "{row_table:?} {changer:?} {both}");
            }
        }
    }
}

/// The delete of a link's row can be chosen on its own.
#[test]
fn a_link_row_the_caller_lets_go_stays_gone_when_its_end_is_kept() {
    for row_table in ROW_TABLES {
        for changer in [Side::Target, Side::Source] {
            for kept in [Side::Target, Side::Source] {
                let world = World::new(row_table);
                let row = world.rows[0];
                let (changes, _) = world.branches(changer);
                world
                    .home
                    .act(changes, |tx| tx.put(row, NOTED, vec![text("changed")]))
                    .unwrap();
                world.diverge(changer, Change::Moves);
                let resolutions = resolving(&world.home, world.fork, |conflict| {
                    match conflict.entity() == row {
                        true => kept,
                        false => changer,
                    }
                });
                world.merge(resolutions);
                let mut expected = world.whole(ELSEWHERE);
                if kept == changer {
                    expected.rows[0].as_mut().unwrap().2 = vec![text("changed")];
                } else {
                    expected.links[0] = false;
                    expected.rows[0] = None;
                    expected.named[1] = false;
                }
                assert_eq!(world.held(), expected, "{row_table:?} {changer:?} {kept:?}");
            }
        }
    }
}

/// Putting a link's row back writes it, so it takes the right to.
#[test]
fn keeping_a_link_row_takes_write_on_its_partition() {
    for changer in [Side::Target, Side::Source] {
        for rights in [&[Ability::Read][..], &[Ability::Read, Ability::Write]] {
            let world = World::new(OTHER);
            world.diverge(changer, Change::Moves);
            let edit = [Ability::Read, Ability::Write];
            world.let_merge();
            for scope in [SCOPE, ELSEWHERE] {
                admit(&world.home, principal(ACTOR), scope, &edit);
            }
            admit(&world.home, principal(ACTOR), LINKS, rights);
            let options = MergeOptions {
                resolutions: keeping(&world.home, world.fork, changer),
                ..as_actor()
            };
            let merged = world.home.merge_branch(MAIN, world.fork, &options, None);
            if rights.contains(&Ability::Write) {
                merged.unwrap();
                assert_eq!(world.held(), world.whole(ELSEWHERE), "{changer:?}");
            } else {
                assert!(matches!(merged, Err(Error::Authz(_))), "{merged:?}");
            }
        }
    }
}

/// A reviewer who may not read a link's row is not told of the link, as no
/// view tells them of it.
#[test]
fn a_review_lists_a_kept_link_only_to_a_reader_of_its_row() {
    for reads_rows in [false, true] {
        let world = World::new(OTHER);
        world.diverge(Side::Source, Change::Moves);
        let reader = principal(ACTOR);
        for scope in [SCOPE, ELSEWHERE] {
            admit(&world.home, reader, scope, &[Ability::Read]);
        }
        if reads_rows {
            admit(&world.home, reader, LINKS, &[Ability::Read]);
        }
        let plan = keeping(&world.home, world.fork, Side::Source);
        assert!(plan.choice(&directory_key(world.nodes[1])).is_some());
        let (review, _) = world
            .home
            .ref_transaction(MAIN, reader.into())
            .review_merge(
                world.fork,
                &plan,
                reader,
                &Default::default(),
                &unbounded_work(),
            )
            .unwrap();
        assert!(review.preview.conflicts.is_empty());
        let landed = review.landed.unwrap();
        assert_eq!(landed.edges.len(), if reads_rows { 2 } else { 0 });
        assert_eq!(
            landed
                .rows
                .iter()
                .any(|row| world.rows.contains(&row.entity)),
            reads_rows
        );
    }
}
