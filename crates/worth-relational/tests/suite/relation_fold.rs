use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{Error, FoldEvidence, FoldLine, FoldNode, RelationDecl, RelationFold};
use worth_value::{
    encode_column, ColumnReader, ColumnWriter, FoldDisclosure, FoldLaw, FoldMode, GraphBreach,
    GraphLaw, Reduced, TypeFingerprint, WorthBinaryValue, WorthSummary,
};

const TABLE: TableId = TableId::new(1);
fn id(n: u64) -> EntityId {
    EntityId::new(TABLE, n, 0)
}

fn relation() -> RelationDecl {
    RelationDecl::new(1, TABLE, TABLE).law(GraphLaw::Acyclic)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Amount(u64);

impl WorthBinaryValue for Amount {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("fold.amount", 1);
    const MIN_WIRE_BYTES: usize = 8;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        input.read().map(Self)
    }
}

impl WorthSummary for Amount {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self(0)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(self.0.saturating_add(later.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(0), Self(1), Self(u64::MAX)]
    }
}

const READER: u8 = 0;
const WITHHELD: u8 = 1;
const RELEASED: u8 = 2;
struct Mass<const MODE: u8>;
impl<const MODE: u8> FoldLaw for Mass<MODE> {
    type Node = (u64, Rc<Cell<usize>>);
    type Edge = u64;
    type Summary = Amount;
    fn node((tare, calls): Self::Node) -> Amount {
        calls.set(calls.get() + 1);
        Amount(tare)
    }
    fn edge(q: u64, child: &Amount) -> Amount {
        Amount(q.saturating_mul(child.0))
    }
}
impl<const MODE: u8> FoldDisclosure for Mass<MODE> {
    const MODE: FoldMode = match MODE {
        WITHHELD => FoldMode::WithheldTargets {
            reason: "do not ship an incomplete weight",
        },
        RELEASED => FoldMode::Releases {
            reason: "carriers need total weight",
        },
        _ => FoldMode::Default,
    };
}

#[derive(Default)]
struct Item {
    tare: u64,
    note: u64,
    calls: Rc<Cell<usize>>,
}
type Graph = BTreeMap<EntityId, FoldNode<Item, u64>>;
type Records<const MODE: u8> = BTreeMap<EntityId, FoldEvidence<Mass<MODE>>>;

fn graph(count: u64) -> Graph {
    (0..count)
        .map(|i| {
            (
                id(i),
                FoldNode {
                    visible: true,
                    readable: true,
                    row: Item::default(),
                    lines: vec![],
                },
            )
        })
        .collect()
}

fn link(g: &mut Graph, parent: u64, target: u64, weight: u64) {
    g.get_mut(&id(parent)).unwrap().lines.push(FoldLine {
        target: id(target),
        id: None,
        readable: true,
        row: weight,
    });
}

fn settle<const MODE: u8>(
    g: &Graph,
    records: &mut Records<MODE>,
) -> Result<(Reduced<Amount>, usize, usize), Error> {
    let mut staged = Vec::new();
    let answer = RelationFold::<Mass<MODE>>::new(&relation(), id(0))?
        .settle(
            g,
            Some(&()),
            |row, ()| (row.tare, row.calls.clone()),
            |id| records.get(&id),
            |id, evidence| staged.push((id, evidence)),
        )?
        .unwrap();
    let steps = staged.len();
    records.extend(staged);
    let calls = g.values().map(|n| n.row.calls.replace(0)).sum();
    Ok((answer, steps, calls))
}

fn vector(source: &str, name: &str) -> Vec<u64> {
    source
        .split_once(&format!("def {name} : List Nat := ["))
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect()
}

#[test]
fn diamond_counts_paths_but_evaluates_each_node_once() {
    let mut g = graph(4);
    for (p, c, w) in [(0, 1, 2), (0, 2, 3), (1, 3, 5), (2, 3, 7)] {
        link(&mut g, p, c, w);
    }
    let mut records = Records::<READER>::new();
    let mut seen = Vec::new();
    for (tare, expected) in [(1, 4), (1, 0), (2, 4), (0, 4)] {
        g.get_mut(&id(3)).unwrap().row.tare = tare;
        let (answer, steps, calls) = settle(&g, &mut records).unwrap();
        assert_eq!((steps, calls), (expected, expected));
        let Reduced::Complete(Amount(total)) = answer else {
            panic!()
        };
        assert_eq!(total, tare * (2 * 5 + 3 * 7));
        seen.push(total);
    }
    assert_eq!(
        seen,
        vector(
            include_str!("../../../../proofs/lean/relational/RelationFold.lean"),
            "fold_vector"
        )
    );
}

#[test]
fn deep_chain_and_equal_child_cutoff() {
    for n in [60, 1000] {
        let mut g = graph(n);
        for i in 1..n {
            link(&mut g, i - 1, i, 1);
        }
        let mut records = Records::<READER>::new();
        for tare in [1, 2] {
            g.get_mut(&id(n - 1)).unwrap().row.tare = tare;
            assert_eq!(
                settle(&g, &mut records).unwrap(),
                (Reduced::Complete(Amount(tare)), n as usize, n as usize)
            );
        }
        // A shortcut to the same depth as its parent defeats reverse BFS alone.
        link(&mut g, n - 3, n - 1, 3);
        assert_eq!(
            settle(&g, &mut records).unwrap().0,
            Reduced::Complete(Amount(8))
        );
        let lines = &mut g.get_mut(&id(n - 3)).unwrap().lines;
        lines[0].row = 2;
        lines[1].row = 2;
        assert_eq!(
            settle(&g, &mut records).unwrap(),
            (Reduced::Complete(Amount(8)), 1, 1)
        );
    }
}

#[test]
fn five_hundred_unread_edits_do_no_fold_work() {
    let mut g = graph(501);
    for i in 1..=500 {
        link(&mut g, 0, i, 1);
    }
    let mut records = Records::<READER>::new();
    assert_eq!(settle(&g, &mut records).unwrap().2, 501);
    for node in g.values_mut().skip(1) {
        node.row.note += 1;
    }
    assert_eq!(
        settle(&g, &mut records).unwrap(),
        (Reduced::Complete(Amount(0)), 0, 0)
    );
    g.get_mut(&id(7)).unwrap().row.tare = 42;
    assert_eq!(
        settle(&g, &mut records).unwrap(),
        (Reduced::Complete(Amount(42)), 2, 2)
    );
}

#[test]
fn invalid_declarations_and_cycle_refuse_before_any_evaluation() {
    for decl in [
        RelationDecl::new(1, TABLE, TABLE),
        RelationDecl::new(1, TABLE, TableId::new(2)).law(GraphLaw::Acyclic),
    ] {
        assert!(RelationFold::<Mass<READER>>::new(&decl, id(0)).is_err());
    }
    let mut g = graph(4);
    for (p, c) in [(0, 1), (1, 2), (2, 1), (0, 3)] {
        link(&mut g, p, c, 1);
    }
    let mut records = Records::<READER>::new();
    assert!(matches!(
        settle(&g, &mut records),
        Err(Error::Law {
            law: GraphBreach::Acyclicity,
            ..
        })
    ));
    assert!(g.values().all(|n| n.row.calls.get() == 0));
    assert!(records.is_empty());
}

fn twins<const MODE: u8>() -> Vec<u64> {
    let mut records = Records::<MODE>::new();
    let mut result = Vec::new();
    for (i, items) in [vec![], vec![(8, 6)], vec![(2, 1), (7, 2), (9, 3)]]
        .into_iter()
        .enumerate()
    {
        let mut g = graph(10);
        g.get_mut(&id(0)).unwrap().row.tare = 5;
        for (target, tare) in items {
            let n = g.get_mut(&id(target)).unwrap();
            n.visible = false;
            n.readable = false;
            n.row.tare = tare;
            link(&mut g, 0, target, 1);
        }
        let (answer, steps, calls) = settle(&g, &mut records).unwrap();
        if MODE != RELEASED {
            assert_eq!(records.len(), 1);
            if i == 2 || (MODE == READER && i == 1) {
                assert_eq!((steps, calls), (0, 0));
            }
        }
        match answer {
            Reduced::Complete(Amount(n)) => result.extend([1, n]),
            Reduced::Undisclosed => result.extend([0, 0]),
        }
    }
    result
}

#[test]
fn hidden_targets_convey_only_the_declared_result() {
    let observed = [twins::<READER>(), twins::<WITHHELD>(), twins::<RELEASED>()].concat();
    assert_eq!(
        observed,
        vector(
            include_str!(
                "../../../../proofs/lean/composition/reduced_disclosure/ReducedDisclosure.lean"
            ),
            "fold_disclosure_vector"
        )
    );
}

#[test]
fn denied_node_or_line_absorbs_upward_even_through_zero_weight() {
    let mut g = graph(3);
    link(&mut g, 0, 1, 0);
    link(&mut g, 1, 2, 1);
    for field in [true, false] {
        g.get_mut(&id(2)).unwrap().readable = field;
        g.get_mut(&id(1)).unwrap().lines[0].readable = !field;
        assert_eq!(
            settle(&g, &mut Records::<READER>::new()).unwrap().0,
            Reduced::Undisclosed
        );
        assert_eq!(
            settle(&g, &mut Records::<WITHHELD>::new()).unwrap().0,
            Reduced::Undisclosed
        );
        assert_eq!(
            settle(&g, &mut Records::<RELEASED>::new()).unwrap().0,
            Reduced::Complete(Amount(0))
        );
    }
}

// An independent recursive expansion. It deliberately repeats shared subtrees.
fn explode(g: &Graph, at: EntityId, mode: u8) -> Option<u64> {
    let node = &g[&at];
    if !node.readable && mode != RELEASED {
        return None;
    }
    let mut total = node.row.tare;
    for line in &node.lines {
        if !g[&line.target].visible && mode != RELEASED {
            if mode == WITHHELD {
                return None;
            }
            continue;
        }
        if !line.readable && mode != RELEASED {
            return None;
        }
        total += line.row * explode(g, line.target, mode)?;
    }
    Some(total)
}

#[test]
fn seeded_dag_edits_match_cold_explosion_in_every_mode() {
    let mut seed = 131_u64;
    let mut draw = |limit| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 30) % limit
    };
    let mut g = graph(12);
    for i in 0..11 {
        link(&mut g, i, i + 1, 1);
    }
    let mut reader = Records::<READER>::new();
    let mut withheld = Records::<WITHHELD>::new();
    let mut released = Records::<RELEASED>::new();
    for step in 0..500 {
        let p = draw(11);
        let target = p + 1 + draw(11 - p);
        let n = g.get_mut(&id(p)).unwrap();
        match draw(6) {
            0 => n.row.tare = draw(20),
            1 => n.readable = !n.readable,
            2 => {
                let child = g.get_mut(&id(target)).unwrap();
                child.visible = !child.visible;
            }
            3 => n.lines.retain(|l| l.target != id(target)),
            op => {
                if let Some(line) = n.lines.iter_mut().find(|l| l.target == id(target)) {
                    if op == 4 {
                        line.row = draw(5);
                    } else {
                        line.readable = !line.readable;
                    }
                } else {
                    link(&mut g, p, target, draw(5));
                }
            }
        }
        for (mode, result) in [
            (READER, settle(&g, &mut reader)),
            (WITHHELD, settle(&g, &mut withheld)),
            (RELEASED, settle(&g, &mut released)),
        ] {
            let expected = explode(&g, id(0), mode)
                .map_or(Reduced::Undisclosed, |n| Reduced::Complete(Amount(n)));
            assert_eq!(result.unwrap().0, expected, "step {step}, mode {mode}");
        }
    }
}

mod words;
