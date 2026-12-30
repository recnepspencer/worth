use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Word {
    own: u32,
    ancestors: u32,
}
impl WorthBinaryValue for Word {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("fold.policy", 1);
    const MIN_WIRE_BYTES: usize = 8;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.own)?;
        out.write(&self.ancestors)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        Ok(Self {
            own: input.read()?,
            ancestors: input.read()?,
        })
    }
}

impl WorthSummary for Word {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self {
            own: 0,
            ancestors: 0,
        }
    }
    fn combine(&self, later: &Self) -> Self {
        Self {
            own: self.own | later.own,
            ancestors: self.ancestors | later.ancestors,
        }
    }
    fn samples() -> Vec<Self> {
        vec![
            Self::empty(),
            Self {
                own: 1,
                ancestors: 2,
            },
            Self {
                own: 0,
                ancestors: u32::MAX,
            },
        ]
    }
}

struct Policy;
impl FoldDisclosure for Policy {
    const MODE: FoldMode = FoldMode::Releases {
        reason: "stewards need inherited flags",
    };
}
impl FoldTypes for Policy {
    type Node = u32;
    type Edge = ();
    type Summary = Word;
}
impl FoldLaw for Policy {
    fn node(own: u32) -> Word {
        Word { own, ancestors: 0 }
    }
    fn edge((): (), child: &Word) -> Word {
        Word {
            own: 0,
            ancestors: child.own | child.ancestors,
        }
    }
}

#[test]
fn sparse_release_preserves_129_distinct_tags_and_reruns_only_the_edited_key() {
    let mut g = BTreeMap::new();
    for n in 0..=5 {
        let mut tags = BTreeMap::new();
        if n == 0 {
            tags.insert(0, 1);
        } else {
            tags.insert((n - 1) * 100, if n == 5 { 1 } else { u32::MAX });
        }
        let lines = if n == 5 {
            vec![]
        } else {
            vec![FoldLine {
                readable: false,
                ..line(id(n + 1), ())
            }]
        };
        g.insert(
            id(n),
            Part {
                visible: n == 0,
                readable: false,
                row: tags,
                lines,
            },
        );
    }
    let mut records = BTreeMap::new();
    let mut settle = |g: &BTreeMap<_, _>, key: u64| {
        let project = |row: &BTreeMap<u64, u32>| row.get(&key).copied().unwrap_or_default();
        let kept = records.entry(key).or_insert_with(Records::default);
        let (answer, steps) = drive::<Policy, _>(&relation(), id(0), g, project, kept).unwrap();
        let Reduced::Complete(word) = answer else {
            panic!()
        };
        (word, steps)
    };
    let mut bits = 0;
    for k in [0, 100, 200, 300, 400, 999] {
        let (word, _) = settle(&g, k);
        assert_eq!(word.own, u32::from(k == 0));
        assert_eq!(
            word.ancestors,
            match k {
                400 => 1,
                999 => 0,
                _ => u32::MAX,
            }
        );
        assert_eq!(encode_column(&word).unwrap().as_bytes().len() - 8, 8);
        bits += word.ancestors.count_ones();
    }
    assert_eq!(bits, 129);
    g.get_mut(&id(5)).unwrap().row.insert(400, 3);
    assert_eq!(settle(&g, 0).1, 0);
    let ancestors = 3;
    assert_eq!(settle(&g, 400), (Word { own: 0, ancestors }, 6));
}

// The first nonempty item is associative and order-sensitive. A populated
// option occupies nine bytes. The lying declaration tests the wire fence.
#[derive(Clone, Debug, Eq, PartialEq)]
struct First<const WIDTH: usize>(Option<u64>);
impl<const WIDTH: usize> WorthBinaryValue for First<WIDTH> {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("fold.first", 1);
    const MIN_WIRE_BYTES: usize = 1;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        input.read().map(Self)
    }
}
impl<const WIDTH: usize> WorthSummary for First<WIDTH> {
    const MAX_WIRE_BYTES: usize = WIDTH;
    fn empty() -> Self {
        Self(None)
    }
    fn combine(&self, later: &Self) -> Self {
        Self(self.0.or(later.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self::empty(), Self(Some(1)), Self(Some(2))]
    }
}
struct Pick<const WIDTH: usize>;
impl<const WIDTH: usize> FoldTypes for Pick<WIDTH> {
    type Node = u64;
    type Edge = u64;
    type Summary = First<WIDTH>;
}
impl<const WIDTH: usize> FoldLaw for Pick<WIDTH> {
    fn node(n: u64) -> Self::Summary {
        First((n != 0).then_some(n))
    }
}
impl FoldDisclosure for Pick<9> {}
impl FoldDisclosure for Pick<8> {
    const MODE: FoldMode = FoldMode::Releases {
        reason: "show the selected rank",
    };
}

#[test]
fn identified_line_order_and_plain_target_order_ignore_arrival() {
    let mut g = graph(3);
    g.get_mut(&id(1)).unwrap().row.tare = 10;
    g.get_mut(&id(2)).unwrap().row.tare = 20;
    link(&mut g, 0, 2, 1);
    link(&mut g, 0, 1, 1);
    let first = |decl: &RelationDecl, g: &Graph| {
        drive::<Pick<9>, _>(
            decl,
            id(0),
            g,
            |r| r.tare,
            &mut Records::<Pick<9>>::default(),
        )
        .unwrap()
        .0
    };
    assert_eq!(first(&relation(), &g), Reduced::Complete(First(Some(10))));
    let identified = relation().identified_by(SchemaAspectId::new(7));
    let lines = &mut g.get_mut(&id(0)).unwrap().lines;
    lines.reverse();
    lines[0].id = Some(id(90));
    lines[1].id = Some(id(70));
    assert_eq!(first(&identified, &g), Reduced::Complete(First(Some(20))));
}

#[test]
fn actual_ninth_byte_refuses_in_the_driver_and_the_settled_release() {
    let mut g = graph(2);
    link(&mut g, 0, 1, 1);
    g.get_mut(&id(0)).unwrap().row.tare = 1;
    let mut records = Records::<Pick<8>>::default();
    let result = drive::<Pick<8>, _>(&relation(), id(0), &g, |r| r.tare, &mut records);
    assert_eq!(result, Err(Error::ReleaseUnavailable));
    let decl = relation();
    let fold = RelationFold::<Pick<8>>::new(&decl, id(0)).unwrap();
    for (rank, visible, expected) in [
        (0, Some(true), Ok(First(None))),
        (1, Some(true), Err(Error::ReleaseUnavailable)),
        (0, None, Err(Error::ReleaseUnavailable)),
    ] {
        let node = FoldNode {
            readable: true,
            row: rank,
            lines: vec![FoldLine {
                visible,
                ..line(id(1), (1, First(None)))
            }],
        };
        assert_eq!(fold.released(node, |n| Ok(*n), |e| Ok(*e)), expected);
    }
}
