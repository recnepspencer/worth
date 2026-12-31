//! Reopen between edits so each validation must reconstruct persisted evidence.
use crate::suite::fixture::{
    config, grant, principal, Interlude, TurnedDown, Vault, EDITOR, SCOPE, VIEWER,
};
use crate::suite::lean_vectors::{definition, items, numbers, vector};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue,
    WorthProducer, WorthQuestion, WorthSchema,
};
use worth_query_host::Stop;
use worth_query_host::{
    Acted, Demanded, Draft, Error, ExecutionStop, GrantTarget, Home, PinnedSnapshot, RamDisk,
    RamMedia, Run, ScopeKey, Session, SnapshotRead,
};

#[derive(WorthSchema)]
#[worth(entity = "parts.node")]
pub struct Node {
    value: u64,
}

#[derive(WorthSchema)]
#[worth(entity="parts.child",disclosed_with=Node)]
pub struct Child {
    parent: EntityRef<Node>,
    value: u64,
}

#[derive(WorthSchema)]
#[worth(relation="parts.link",from=Node,to=Node)]
pub struct Link;

type Id = EntityRef<Node>;

/// What is added up.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "parts.tally")]
#[repr(u8)]
pub enum Tally {
    /// This node's value.
    Node(Id) = 1,
    /// The target and another node, and twice the owner's links to it.
    Traced { owner: Id, target: Id, other: Id } = 2,
    /// One where the owner has a child under `x`.
    Keyed(Id) = 3,
    /// The value of every node linked to this one.
    Incoming(Id) = 4,
    /// How many nodes this one is linked with, one way or the other.
    Linked { id: Id, incoming: bool } = 5,
    /// The drawing of this vault, read in at most this many bytes.
    Drawing(EntityRef<Vault>, u64) = 6,
    /// What the audit makes of these links, or seven where it fails.
    Audited(Id) = 7,
    /// Number of paths of length two, including paths with shared ends.
    TwoHops(Id) = 8,
}

impl WorthQuestion for Tally {}

#[derive(WorthProducer)]
#[worth(producer="parts.total", evaluation=fresh, question=Tally, output=u64, reads(Node::VALUE, Child::PARENT, Vault::LABEL), outgoing(Link), uses(Audit))]
pub struct Total;

/// A total that may be declined. It names no relation.
#[derive(WorthProducer)]
#[worth(producer="parts.audit", evaluation=fresh, question=Handling, output=u64, refusal=TurnedDown, reads(Node::VALUE))]
pub struct Audit;

/// Links to count, and whether a refusal to is declined or taken for none.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "parts.handling")]
pub struct Handling {
    pub id: Id,
    pub incoming: bool,
    pub declines: bool,
}

impl WorthQuestion for Handling {}

#[derive(WorthProducer)]
#[worth(producer="parts.single", evaluation=fresh, question=Tally, output=u64, reads(Node::VALUE))]
pub struct Single;

#[derive(WorthAction)]
#[worth(action = "parts.edit", writes(Node, Child, Vault))]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(action = "parts.connect", writes(Link))]
pub struct Connect {}

#[derive(WorthAction)]
#[worth(action = "parts.batch", writes_from(Edit, Connect))]
pub struct Batch {}

worth_program! {
    pub struct Parts;
    name:"parts",entities:[Node,Child,Vault],relations:[Link],actions:[Batch],
    producers:[Total,Audit,Single],authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Parts> {
    held(disk).0
}

/// The parts, holding a total between opening a drawing and answering.
fn held(disk: &RamDisk) -> (Home<Parts>, Interlude) {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = Home::<Parts>::builder(RamMedia::new(disk), config())
        .recipe::<Total>(move |c, tally| {
            let value = |id: Id| Ok::<_, Error>(c.get(id)?.map_or(0, |node| node.value));
            Ok(match tally {
                Tally::Node(id) => value(*id)?,
                Tally::Traced {
                    owner,
                    target,
                    other,
                } => {
                    let ids = c.neighbors::<Link>(*owner, 8)?;
                    assert!(ids.is_empty() || ids == [*target]);
                    value(*target)? + value(*other)? + 2 * ids.len() as u64
                }
                Tally::Keyed(owner) => {
                    u64::from(c.class_child_keyed::<Child>(*owner, b"x")?.is_some())
                }
                Tally::TwoHops(root) => {
                    let mut paths = 0;
                    for owner in c.neighbors::<Link>(*root, 64)? {
                        paths += c.neighbors::<Link>(owner, 8)?.len() as u64;
                    }
                    paths
                }
                Tally::Incoming(to) => {
                    let mut total = 0;
                    for id in c.neighbors_in::<Link>(*to, 8)? {
                        total += c.get(id)?.unwrap().value;
                    }
                    total
                }
                Tally::Linked { id, incoming } => match incoming {
                    true => c.neighbors_in::<Link>(*id, 8)?.len() as u64,
                    false => c.neighbors::<Link>(*id, 8)?.len() as u64,
                },
                Tally::Drawing(id, bound) => c
                    .open_blob(*id, Vault::DRAWING, *bound, |reader| {
                        let mut bytes = [0; 4];
                        reader.read_exact(&mut bytes).unwrap();
                        hold.pause();
                        Ok(u64::from(u32::from_le_bytes(bytes)))
                    })?
                    .unwrap(),
                Tally::Audited(id) => {
                    let audit = c.ask::<Audit>(&Handling {
                        id: *id,
                        incoming: false,
                        declines: false,
                    });
                    assert!(matches!(
                        audit,
                        Err(Demanded::Host(Error::OutsideFootprint { .. }))
                    ));
                    7
                }
            })
        })
        .recipe::<Audit>(|c, asked| {
            let ids = match asked.incoming {
                true => c.neighbors_in::<Link>(asked.id, 8),
                false => c.neighbors::<Link>(asked.id, 8),
            };
            let ids = match asked.declines {
                true => ids.map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))?,
                false => ids.unwrap_or_default(),
            };
            Ok(ids.len() as u64)
        })
        .recipe::<Single>(|c, tally| match tally {
            Tally::Node(id) => Ok(c.find(*id)?.map_or(0, |node| node.value)),
            Tally::Linked { id, .. } => Ok(c.neighbors::<Link>(*id, 8)?.len() as u64),
            other @ (Tally::Traced { .. }
            | Tally::Keyed(_)
            | Tally::Incoming(_)
            | Tally::Drawing(..)
            | Tally::TwoHops(_)
            | Tally::Audited(_)) => unreachable!("{other:?}"),
        });
    (home.open().unwrap().0, interlude)
}

fn edit<T>(
    s: &Session<Parts>,
    f: impl FnMut(&mut Draft<'_, Parts, Batch>) -> Result<T, Error>,
) -> T {
    s.act::<Batch, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// How often the total of `tally` ran to be saved for `pin`, and its value.
fn total(home: &Home<Parts>, pin: &PinnedSnapshot<Parts>, tally: &Tally) -> (u64, u64) {
    let save = || home.save::<Total>(pin, tally.clone()).unwrap();
    let (value, ran) = runs::<Parts, Total, _>(home, pin, save);
    (ran, value)
}

#[test]
fn disclosed_rows_and_incident_prefixes_match_the_proved_trace_across_reopens() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let disk = RamDisk::new();
    let mut home = open(&disk);
    let writer = principal(&home, "writer", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", writer),
        EDITOR,
        GrantTarget::Scope(private),
    );
    let (owner, hidden) = edit(&home.session(writer).unwrap(), |d| {
        let mut d = d.subaction::<Edit>();
        Ok((
            d.insert(Node { value: 1 })?,
            d.in_scope(private).insert(Node { value: 8 })?,
        ))
    });
    let target = EntityRef::<Node>::keyed(SCOPE, b"target");
    let traced = Tally::Traced {
        owner,
        target,
        other: hidden,
    };
    let observe = |home: &Home<Parts>| {
        let pin = home.session(reader).unwrap().pin().unwrap();
        total(home, &pin, &traced)
    };
    assert_eq!(observe(&home), (1, 0));
    let ops = numbers(definition(MODEL, "dynamicScript"));
    let expected = items(vector(MODEL, "dynamic_vector"));
    assert_eq!(ops.len(), expected.len());
    for (op, outcome) in ops.into_iter().zip(expected) {
        home.close().unwrap();
        drop(home);
        home = open(&disk);
        let s = home.session(writer).unwrap();
        match op {
            1 => assert_eq!(
                edit(&s, |d| d
                    .subaction::<Edit>()
                    .insert_keyed(b"target", Node { value: 4 })),
                target
            ),
            2 => edit(&s, |d| {
                d.subaction::<Connect>().relate::<Link>(owner, target)
            }),
            3 => edit(&s, |d| d.subaction::<Edit>().set(hidden, Node::VALUE, 9)),
            4 => edit(&s, |d| {
                d.subaction::<Connect>().unrelate::<Link>(owner, target)
            }),
            5 => grant(
                &home,
                ("reveal", reader),
                VIEWER,
                GrantTarget::Scope(private),
            ),
            6 => edit(&s, |d| d.subaction::<Edit>().set(target, Node::VALUE, 7)),
            7 => edit(&s, |d| d.subaction::<Edit>().delete(target)),
            _ => panic!("unknown operation"),
        }
        let [runs, value]: [u64; 2] = numbers(outcome).try_into().unwrap();
        assert_eq!(observe(&home), (runs, value), "op {op}");
        assert_eq!(observe(&home), (0, value));
    }
}

#[test]
fn a_missing_row_is_an_answer_and_an_undeclared_relation_is_refused() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, b"missing");
    assert_eq!(pin.once::<Single>(Tally::Node(id)).unwrap(), 0);
    let links = Tally::Linked {
        id,
        incoming: false,
    };
    let denied = pin.once::<Single>(links);
    assert!(matches!(denied, Err(Error::OutsideFootprint { .. })));
}

#[test]
fn a_recipe_cannot_hide_a_refused_read_behind_an_answer_or_a_refusal() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, b"missing");
    let before = home.media_counters();
    let mut unexpected = Vec::new();
    for incoming in [false, true] {
        for declines in [false, true] {
            let asked = Handling {
                id,
                incoming,
                declines,
            };
            for result in [
                home.persist::<Audit>(&pin, &asked),
                pin.demand::<Audit>(&asked),
            ] {
                if !matches!(
                    result,
                    Err(Error::OutsideFootprint {
                        row: "parts.link",
                        ..
                    })
                ) {
                    unexpected.push((incoming, declines, result));
                }
            }
        }
    }
    assert!(unexpected.is_empty(), "{unexpected:?}");
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(home.media_counters().since(&before).writes, 0);
}

#[test]
fn a_parent_answering_around_a_childs_refused_read_cannot_save_its_fallback() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, b"missing");
    let before = home.media_counters();
    let fallback = home.save::<Total>(&pin, Tally::Audited(id));
    assert_eq!(fallback.unwrap(), 7);
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(home.media_counters().since(&before).writes, 0);
}

#[test]
fn keyed_children_follow_the_owner_across_preview_and_commit() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (a, b) = edit(&s, |d| {
        let mut d = d.subaction::<Edit>();
        Ok((d.insert(Node { value: 1 })?, d.insert(Node { value: 2 })?))
    });
    let observe = || total(&home, &s.pin().unwrap(), &Tally::Keyed(a));
    assert_eq!(observe(), (1, 0));
    let insert = |d: &mut Draft<'_, Parts, Batch>, parent| {
        d.subaction::<Edit>()
            .insert_class_child_keyed(parent, b"x", Child { parent, value: 3 })
    };
    // A new child under another owner leaves this absence valid.
    let other = edit(&s, |d| insert(d, b));
    assert_eq!(observe(), (0, 0));
    edit(&s, |d| d.subaction::<Edit>().set(other, Child::VALUE, 9));
    assert_eq!(observe(), (0, 0));
    s.preview_act::<Batch, _, _>(
        s.principal(),
        None,
        |d| insert(d, a),
        |id, p| {
            assert_eq!(p.class_child_keyed::<Child>(a, b"x")?, Some(id));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(observe(), (0, 0));
    let id = edit(&s, |d| insert(d, a));
    assert_eq!(observe(), (1, 1));
    let pin = s.pin().unwrap();
    assert_eq!(pin.class_child_keyed::<Child>(a, b"x").unwrap(), Some(id));
    assert_eq!(pin.class_child_keyed::<Child>(a, b"y").unwrap(), None);
    edit(&s, |d| d.subaction::<Edit>().delete(other));
    assert_eq!(observe(), (0, 1));
    edit(&s, |d| d.subaction::<Edit>().delete(id));
    assert_eq!(observe(), (0, 0)); // The original absence is valid again.
}

#[test]
fn lazy_attachment_reads_are_bounded_released_and_skipped_on_hits() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let actor = principal(&home, "editor", EDITOR);
    let s = home.session(actor).unwrap();
    let mut writer = s.blobs().writer().unwrap();
    writer.push(b"abcd").unwrap();
    let upload = writer.commit().unwrap();
    let id = edit(&s, |d| {
        let mut d = d.subaction::<Edit>();
        let id = d.insert(Vault {
            label: crate::suite::fixture::text("v"),
            pin: None,
            drawing: None,
        })?;
        d.attach_blob(id, Vault::DRAWING, upload)?;
        Ok(id)
    });
    let drawing = u64::from(u32::from_le_bytes(*b"abcd"));
    let observe = |home: &Home<Parts>| {
        let pin = home.session(actor).unwrap().pin().unwrap();
        total(home, &pin, &Tally::Drawing(id, 4))
    };
    assert_eq!(observe(&home), (1, drawing));
    assert_eq!(observe(&home), (0, drawing));
    drop(s);
    home.close().unwrap();
    drop(home);
    let (home, interlude) = held(&disk);
    assert_eq!(observe(&home), (0, drawing));
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer.pin().unwrap().once::<Total>(Tally::Drawing(id, 4));
    assert!(matches!(withheld, Err(Error::Withheld { .. })));
    let pin = home.session(actor).unwrap().pin().unwrap();
    let refused = pin.once::<Total>(Tally::Drawing(id, 3));
    assert_eq!(
        refused.unwrap_err().interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    // A bound it was never asked under, so that it runs.
    let opened = || pin.once::<Total>(Tally::Drawing(id, 5));
    let result = interlude.during(opened, || {
        let g = home.governance();
        g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"editor"))
            .unwrap();
    });
    assert!(
        matches!(result, Err(Error::ReleaseUnavailable)),
        "{result:?}"
    );
}

#[test]
fn incoming_discovery_follows_only_the_returned_rows_in_a_composed_batch() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (from, to) = edit(&s, |d| {
        let mut rows = d.subaction::<Edit>();
        let from = rows.insert(Node { value: 4 })?;
        let to = rows.insert(Node { value: 7 })?;
        d.subaction::<Connect>().relate::<Link>(from, to)?;
        Ok((from, to))
    });
    let observe = || {
        let pin = s.pin().unwrap();
        let ask = || pin.once::<Total>(Tally::Incoming(to)).unwrap();
        let (value, ran) = runs::<Parts, Total, _>(&home, &pin, ask);
        (ran, value)
    };
    assert_eq!(observe(), (1, 4));
    edit(&s, |d| d.subaction::<Edit>().set(to, Node::VALUE, 11));
    assert_eq!(observe(), (0, 4));
    edit(&s, |d| d.subaction::<Edit>().set(from, Node::VALUE, 12));
    assert_eq!(observe(), (1, 12));
    edit(&s, |d| d.subaction::<Connect>().unrelate::<Link>(from, to));
    assert_eq!(observe(), (1, 0));
}

#[test]
fn a_hidden_child_and_an_absent_child_leave_the_same_public_reading() {
    let world = |hidden_child: bool| {
        let home = open(&RamDisk::new());
        let writer = principal(&home, "writer", EDITOR);
        let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
        let private = ScopeKey::named("private");
        grant(
            &home,
            ("private", writer),
            EDITOR,
            GrantTarget::Scope(private),
        );
        let editor = home.session(writer).unwrap();
        let (visible, hidden) = edit(&editor, |d| {
            let mut d = d.subaction::<Edit>();
            Ok((
                d.insert(Node { value: 7 })?,
                d.in_scope(private).insert(Node { value: 8 })?,
            ))
        });
        let observe = || {
            let pin = reader.pin().unwrap();
            let ask = || pin.once::<Single>(Tally::Node(visible)).unwrap();
            let (value, ran) = runs::<Parts, Single, _>(&home, &pin, ask);
            (ran, value, pin.disclosure_fingerprint().unwrap())
        };
        let (ran, value, posture) = observe();
        assert_eq!((ran, value), (1, 7));
        let child = hidden_child.then(|| {
            edit(&editor, |d| {
                let row = Child {
                    parent: hidden,
                    value: 1,
                };
                d.subaction::<Edit>()
                    .in_scope(private)
                    .insert_class_child_keyed(hidden, b"one", row)
            })
        });
        assert_eq!(observe(), (0, 7, posture));
        let pin = reader.pin().unwrap();
        assert_eq!(
            pin.class_child_keyed::<Child>(hidden, b"one").unwrap(),
            None
        );
        if let Some(child) = child {
            edit(&editor, |d| {
                d.subaction::<Edit>().in_scope(private).delete(child)
            });
        }
        let (ran, value, next) = observe();
        assert_eq!((ran, value, next), (0, 7, posture));
        (ran, value.to_le_bytes(), next)
    };
    assert_eq!(world(false), world(true));
}

#[test]
fn selected_fields_and_empty_regions_follow_the_proved_vector() {
    const MODEL: &str = include_str!("../../../../../proofs/lean/HostSoundness/DynamicReads.lean");
    let ops = numbers(definition(MODEL, "selectionScript"));
    let expected: Vec<_> = items(vector(MODEL, "selection_vector"))
        .into_iter()
        .map(|step| {
            let [runs, value]: [u64; 2] = numbers(step).try_into().unwrap();
            (runs, value)
        })
        .collect();
    for reopen in [false, true] {
        assert_eq!(super::selection::selection_trace(&ops, reopen), expected);
    }
}

#[test]
fn cold_neighbour_comparison_reuses_shared_endpoints_and_detects_a_removed_link() {
    use std::io::Write;
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let (root, owner, end) = edit(&s, |d| {
        let mut rows = d.subaction::<Edit>();
        let root = rows.insert(Node { value: 1 })?;
        let ends = (0..8)
            .map(|value| rows.insert(Node { value }))
            .collect::<Result<Vec<_>, _>>()?;
        let mut last = root;
        for value in 0..64 {
            last = d.subaction::<Edit>().insert(Node { value })?;
            let mut links = d.subaction::<Connect>();
            links.relate::<Link>(root, last)?;
            for &end in &ends {
                links.relate::<Link>(last, end)?;
            }
        }
        Ok((root, last, ends[0]))
    });
    let question = Tally::TwoHops(root);
    assert_eq!(total(&home, &s.pin().unwrap(), &question), (1, 512));
    // The saved answer now has a different basis. Every adjacency must
    // still be checked even though the edit changes no edge.
    edit(&s, |d| d.subaction::<Edit>().set(root, Node::VALUE, 2));
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let pin = s.pin().unwrap();
    let before = home.diagnostics().reading_stats();
    let cost = allocation_counter::measure(|| {
        let ask = || pin.once::<Total>(question.clone()).unwrap();
        assert_eq!(runs::<_, Total, _>(&home, &pin, ask), (512, 0));
    });
    let after = home.diagnostics().reading_stats();
    assert_eq!(after.durable_lookups - before.durable_lookups, 1);
    assert_eq!(after.compared - before.compared, 65);
    writeln!(
        std::io::stderr().lock(),
        "cold adjacency allocations={} bytes={}",
        cost.count_total,
        cost.bytes_total
    )
    .unwrap();
    // Shared endpoints cost about 1.44 MB here. Reopening disclosure
    // for each probe cost 2.30 MB with the same 65 observations.
    assert!(
        cost.bytes_total < 1_900_000,
        "cold neighbour comparison allocated {} bytes, expected fewer than 1,900,000",
        cost.bytes_total
    );
    drop(pin);
    edit(&s, |d| {
        d.subaction::<Connect>().unrelate::<Link>(owner, end)
    });
    assert_eq!(total(&home, &s.pin().unwrap(), &question), (1, 511));
}
