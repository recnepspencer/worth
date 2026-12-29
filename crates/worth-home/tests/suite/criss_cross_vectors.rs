//! The criss-cross Lean model's conformance vector, replayed against
//! production: two branches that each merged the other merge again, and a
//! field, an edge or a persistent name conflicts, settles and leaves the
//! derived output that `CrissCross.lean` records.

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, DerivedDecl, DerivedOutput, DurabilityPolicy, EdgeDirection, EntityName, NameInput,
    NameSpec, NamingBatch, NamingScheme, OfEntity, RelationDecl, Resolutions, Schema, Side, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::field_merge_vectors::{cell, code, lean_vector};
use super::fixture::unbounded_work;
use super::fixture::{clock, open, LINK, NAMES, NODE, SCOPE};

const CRISS_CROSS: &str = include_str!("../../../../proofs/lean/relational/CrissCross.lean");

const FIELD: SchemaAspectId = SchemaAspectId::new(1);
/// Twice the field, 100 for the edge, 1000 while the node holds its name.
const OUTPUT: SchemaAspectId = SchemaAspectId::new(2);

fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .naming(NamingScheme::new(NAMES))
        .aspect(AspectDecl::fields(FIELD, NODE, &[FieldPolicy::Open]))
        .aspect(AspectDecl::fields(OUTPUT, NODE, &[FieldPolicy::Open]))
        .relation(RelationDecl::new(LINK, NODE, NODE))
        .derived(DerivedDecl::tracked(OUTPUT, |reads, node| {
            let field = match reads.get(node, FIELD)?.as_deref() {
                Some([Value::Int(value)]) => 2 * value,
                _ => 0,
            };
            let edges = reads.neighbors(LINK, EdgeDirection::Out, node)?.len();
            let edges = 100 * i64::try_from(edges).expect("an edge or none");
            let name = reads.name_of(node)?.map_or(0, |_| 1000);
            Ok(DerivedOutput::Inline(vec![Value::Int(
                field + edges + name,
            )]))
        }))
        .build()
        .expect("the schema is valid")
}

/// What a vector row is about: a field of `node`, its edge to itself, which
/// its own producer may read, or the name it was born with, which `other`
/// may come to hold.
struct Subject {
    kind: u64,
    node: EntityId,
    other: EntityId,
    name: Option<EntityName>,
}

impl Subject {
    fn code(&self, home: &Home, branch: BranchId) -> u64 {
        let mut tx = home.begin(branch, None).unwrap();
        match (self.kind, self.name) {
            (0, _) => code(tx.get(self.node, FIELD).unwrap()),
            (1, _) => u64::from(tx.targets(LINK, self.node).unwrap() == [self.node]),
            (_, None) => 0,
            (_, Some(name)) => match tx.lineage(name).unwrap() {
                lineage if !lineage.is_live() => 3,
                lineage if lineage.target() == Some(self.node) => 1,
                _ => 2,
            },
        }
    }

    /// Commits `to` on `branch`, if it holds another, and a node of the
    /// commit's own.
    fn write(&self, home: &Home, branch: BranchId, to: u64) {
        let changes = self.code(home, branch) != to;
        home.act(branch, |tx| {
            tx.create(NODE, 0, SCOPE)?;
            match (changes, self.kind, self.name) {
                (false, ..) => Ok(()),
                (_, 0, _) => tx.put(self.node, FIELD, cell(to).expect("a value")),
                (_, 1, _) if to == 1 => tx.relate(LINK, self.node, self.node),
                (_, 1, _) => tx.unrelate(LINK, self.node, self.node),
                (_, _, None) => unreachable!("only a name is named"),
                (_, _, Some(name)) => {
                    let mut batch = NamingBatch::<OfEntity>::new();
                    match to {
                        2 => batch.preserve(NameInput::Existing(name), self.other),
                        3 => batch.retire(NameInput::Existing(name)),
                        other => panic!("no commit makes a name {other}"),
                    };
                    tx.name(&batch).map(drop)
                }
            }
        })
        .unwrap();
    }
}

fn born(home: &Home, kind: u64) -> Subject {
    let (node, other, name) = home
        .act(MAIN, |tx| {
            let [node, other] = [tx.create(NODE, 0, SCOPE)?, tx.create(NODE, 0, SCOPE)?];
            let name = match kind {
                2 => Some(tx.name_entity(node, &NameSpec::new(NAMES, b"x"))?.0),
                _ => None,
            };
            Ok((node, other, name))
        })
        .unwrap()
        .0;
    Subject {
        kind,
        node,
        other,
        name,
    }
}

fn fork(home: &Home, from: BranchId) -> BranchId {
    home.fork(from, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

/// Merges `from` into `into`, choosing `side` for every conflict; answers
/// whether there was one.
fn merge(home: &Home, into: BranchId, from: BranchId, side: Side) -> bool {
    let conflicts = home
        .preview_merge(into, from, &Resolutions::new(), &unbounded_work())
        .unwrap()
        .conflicts;
    let mut options = MergeOptions::default();
    for conflict in &conflicts {
        options.resolutions.choose(conflict, side);
    }
    if !conflicts.is_empty() {
        let unchosen = home.merge_branch(into, from, &MergeOptions::default(), None);
        assert!(unchosen.is_err(), "a conflict is refused until chosen");
    }
    home.merge_branch(into, from, &options, None).unwrap();
    !conflicts.is_empty()
}

#[test]
fn fields_edges_and_names_merge_across_a_criss_cross_as_the_lean_model_records() {
    let vector = lean_vector(CRISS_CROSS, "crissVector");
    assert!(!vector.is_empty() && vector.len().is_multiple_of(10));
    for row in vector.chunks(10) {
        let &[kind, root, left, right, target, source, choice, conflict, merged, output] = row
        else {
            unreachable!("rows are ten wide");
        };
        let home = open(&RamDisk::new(), schema(), &clock());
        let subject = born(&home, kind);
        subject.write(&home, MAIN, root);
        let right_branch = fork(&home, MAIN);
        // The left branch commits once more, so equal changes have
        // different clocks.
        subject.write(&home, MAIN, root);
        subject.write(&home, MAIN, left);
        let left_before = fork(&home, MAIN);
        subject.write(&home, right_branch, right);
        merge(&home, MAIN, right_branch, Side::Target);
        merge(&home, right_branch, left_before, Side::Target);
        subject.write(&home, MAIN, target);
        subject.write(&home, right_branch, source);

        let side = if choice == 1 {
            Side::Target
        } else {
            Side::Source
        };
        let asked = merge(&home, MAIN, right_branch, side);
        let held = home.begin(MAIN, None).unwrap().get(subject.node, OUTPUT);
        assert_eq!(
            (
                u64::from(asked),
                subject.code(&home, MAIN),
                code(held.unwrap())
            ),
            (conflict, merged, output),
            "row {row:?}"
        );
    }
}
