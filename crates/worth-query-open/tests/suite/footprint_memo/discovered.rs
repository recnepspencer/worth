//! Reopen between edits so each validation must reconstruct persisted evidence.
use crate::suite::fixture::{
    config, grant, principal, Interlude, TextKey, TurnedDown, Vault, EDITOR, SCOPE, VIEWER,
};
use crate::suite::lean_vectors::{definition, items, numbers, vector};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, InlineBytes, RebacPolicy, ScopeKey,
    WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Demanded, Draft, Error, GrantTarget, Home, ReadHead, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

#[derive(WorthEntity)]
#[worth(name = "parts.node", keyed = TextKey)]
pub struct Node {
    value: u64,
}

#[derive(WorthEntity)]
#[worth(name="parts.child",disclosed_with=Node,keyed=TextKey)]
pub struct Child {
    parent: EntityRef<Node>,
    value: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="parts.link",from=Node,to=Node)]
pub struct Link;

type Id = EntityRef<Node>;

/// What is added up.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "parts.tally")]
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

#[worth_query_decl::question(name="parts.total", question=Tally, output=u64, outgoing(Link), uses(Audit),)]
pub struct Total;

/// The audit has an explicit field ceiling, so it cannot inspect the whole node.
#[worth_query_decl::question(name="parts.audit", question=Handling, output=u64, refusal=TurnedDown, memo(Node::VALUE))]
pub struct Audit;

/// Links to count, and whether a refusal to is declined or taken for none.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "parts.handling")]
pub struct Handling {
    pub id: Id,
    pub incoming: bool,
    pub declines: bool,
}

#[worth_query_decl::question(name="parts.single", question=Tally, output=u64,)]
pub struct Single;

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "parts.edit_op")]
#[repr(u8)]
pub enum EditOp {
    InsertNode {
        scope_raw: Option<u64>,
        value: u64,
    } = 1,
    InsertNodeKeyed {
        key: worth_query_decl::BoundedString<64>,
        value: u64,
    } = 2,
    SetNodeValue {
        node: Id,
        value: u64,
    } = 3,
    DeleteNode {
        node: Id,
    } = 4,
    InsertChild {
        scope_raw: Option<u64>,
        parent: Id,
        key: worth_query_decl::BoundedString<64>,
        value: u64,
    } = 5,
    SetChildValue {
        child: EntityRef<Child>,
        value: u64,
    } = 6,
    DeleteChild {
        scope_raw: Option<u64>,
        child: EntityRef<Child>,
    } = 7,
    InsertVaultWithBlob {
        blob: InlineBytes<256>,
    } = 8,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.edit_out",version=1,life=owner)]
pub struct EditOut {
    pub nodes: worth_query_decl::BoundedVec<Id, 4096>,
    pub children: worth_query_decl::BoundedVec<EntityRef<Child>, 4096>,
    pub vaults: worth_query_decl::BoundedVec<EntityRef<Vault>, 4096>,
}

pub type Edit = EditParts;
#[worth_query_host::action(name = "parts.edit", writes(Node, Child, Vault))]
pub fn edit_parts(d: &mut Draft<'_, Parts, Edit>, op: EditOp) -> Result<EditOut, Error> {
    let mut out = EditOut::default();
    match op {
        EditOp::InsertNode { scope_raw, value } => {
            let id = match scope_raw {
                Some(raw) => d
                    .in_scope(ScopeKey::__from_raw_storage(raw))
                    .insert(Node { value })?,
                None => d.insert(Node { value })?,
            };
            out.nodes.try_push(id)?;
        }
        EditOp::InsertNodeKeyed { key, value } => {
            out.nodes
                .try_push(d.insert_keyed(&TextKey::new(key.as_str()), Node { value })?)?;
        }
        EditOp::SetNodeValue { node, value } => d.set(node, Node::VALUE, value)?,
        EditOp::DeleteNode { node } => d.delete(node)?,
        EditOp::InsertChild {
            scope_raw,
            parent,
            key,
            value,
        } => {
            let row = Child { parent, value };
            let id = match scope_raw {
                Some(raw) => d.in_scope(ScopeKey::__from_raw_storage(raw)).insert_child(
                    parent,
                    &TextKey::new(key.as_str()),
                    row,
                )?,
                None => d.insert_child(parent, &TextKey::new(key.as_str()), row)?,
            };
            out.children.try_push(id)?;
        }
        EditOp::SetChildValue { child, value } => d.set(child, Child::VALUE, value)?,
        EditOp::DeleteChild { scope_raw, child } => match scope_raw {
            Some(raw) => d
                .in_scope(ScopeKey::__from_raw_storage(raw))
                .delete(child)?,
            None => d.delete(child)?,
        },
        EditOp::InsertVaultWithBlob { blob } => {
            let upload =
                worth_query_decl::lowering::decode_admitted::<worth_query_host::StagedBlobId>(
                    blob.as_bytes(),
                    worth_query_decl::lowering::DecodeBudget::STORED,
                )?;
            let id = d.insert(Vault {
                label: crate::suite::fixture::text("v"),
                pin: None,
                drawing: None,
            })?;
            d.attach_blob(id, Vault::DRAWING, upload)?;
            out.vaults.try_push(id)?;
        }
    }
    Ok(out)
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "parts.connect_op")]
#[repr(u8)]
pub enum ConnectOp {
    Relate { from: Id, to: Id } = 1,
    Unrelate { from: Id, to: Id } = 2,
}

#[worth_query_host::action(name = "parts.connect", writes(Link))]
pub fn connect(d: &mut Draft<'_, Parts, Connect>, op: ConnectOp) -> Result<(), Error> {
    match op {
        ConnectOp::Relate { from, to } => d.relate::<Link>(from, to),
        ConnectOp::Unrelate { from, to } => d.unrelate::<Link>(from, to),
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "parts.batch_op")]
#[repr(u8)]
pub enum BatchOp {
    Edit(EditOp) = 1,
    Connect(ConnectOp) = 2,
    SeedIncomingPair = 3,
    SeedTwoHops = 4,
}

#[worth_query_host::action(name = "parts.batch", writes_from(Edit, Connect))]
pub fn batch(
    d: &mut Draft<'_, Parts, Batch>,
    ops: worth_query_decl::BoundedVec<BatchOp, 4096>,
) -> Result<EditOut, Error> {
    let mut out = EditOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            BatchOp::Edit(op) => {
                let sub = d.subaction(Edit { op })?;
                out.nodes.try_extend(sub.nodes)?;
                out.children.try_extend(sub.children)?;
                out.vaults.try_extend(sub.vaults)?;
            }
            BatchOp::Connect(op) => d.subaction(Connect { op })?,
            BatchOp::SeedIncomingPair => {
                let from = d
                    .subaction(Edit {
                        op: EditOp::InsertNode {
                            scope_raw: None,
                            value: 4,
                        },
                    })?
                    .nodes[0];
                let to = d
                    .subaction(Edit {
                        op: EditOp::InsertNode {
                            scope_raw: None,
                            value: 7,
                        },
                    })?
                    .nodes[0];
                d.subaction(Connect {
                    op: ConnectOp::Relate { from, to },
                })?;
                out.nodes.try_extend([from, to])?;
            }
            BatchOp::SeedTwoHops => {
                let root = d
                    .subaction(Edit {
                        op: EditOp::InsertNode {
                            scope_raw: None,
                            value: 1,
                        },
                    })?
                    .nodes[0];
                let mut ends = Vec::new();
                for value in 0..8 {
                    ends.push(
                        d.subaction(Edit {
                            op: EditOp::InsertNode {
                                scope_raw: None,
                                value,
                            },
                        })?
                        .nodes[0],
                    );
                }
                let mut last = root;
                for value in 0..64 {
                    last = d
                        .subaction(Edit {
                            op: EditOp::InsertNode {
                                scope_raw: None,
                                value,
                            },
                        })?
                        .nodes[0];
                    d.subaction(Connect {
                        op: ConnectOp::Relate {
                            from: root,
                            to: last,
                        },
                    })?;
                    for &end in &ends {
                        d.subaction(Connect {
                            op: ConnectOp::Relate {
                                from: last,
                                to: end,
                            },
                        })?;
                    }
                }
                out.nodes.try_extend([root, last, ends[0]])?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Parts;
    name:"parts",

    declare: [Node,Child,Vault, Edit, Connect, Batch, Total, Audit, Single, Link],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Parts> {
    held(disk).0
}

/// The parts, holding a total between opening a drawing and answering.
fn held(disk: &RamDisk) -> (Home<Parts>, Interlude) {
    let interlude = Interlude::default();
    let hold = interlude.clone();
    let home = worth_query_open::HomeBuilder::<Parts>::new(RamMedia::new(disk), config())
        .bind_recipe::<Total>(move |c, tally| {
            let value = |id: Id| Ok::<_, Error>(c.get_row(id)?.map_or(0, |node| node.value));
            Ok(match tally {
                Tally::Node(id) => value(*id)?,
                Tally::Traced {
                    owner,
                    target,
                    other,
                } => {
                    let ids = c.neighbor_ids::<Link>(*owner, 8)?.into_prefix();
                    assert!(ids.is_empty() || ids == [*target]);
                    value(*target)? + value(*other)? + 2 * ids.len() as u64
                }
                Tally::Keyed(owner) => {
                    u64::from(c.get_child::<Child>(*owner, &TextKey::new("x"))?.is_some())
                }
                Tally::TwoHops(root) => {
                    let mut paths = 0;
                    for owner in c.neighbor_ids::<Link>(*root, 64)?.into_prefix() {
                        paths += c.neighbor_ids::<Link>(owner, 8)?.into_prefix().len() as u64;
                    }
                    paths
                }
                Tally::Incoming(to) => {
                    let mut total = 0;
                    for id in c.neighbor_ids_in::<Link>(*to, 8)?.into_prefix() {
                        total += c.get_row(id)?.unwrap().value;
                    }
                    total
                }
                Tally::Linked { id, incoming } => match incoming {
                    true => c.neighbor_ids_in::<Link>(*id, 8)?.into_prefix().len() as u64,
                    false => c.neighbor_ids::<Link>(*id, 8)?.into_prefix().len() as u64,
                },
                Tally::Drawing(id, bound) => c
                    .decode_blob(*id, Vault::DRAWING, *bound, |reader| {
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
                        Err(Demanded::Host(ref e)) if e.code() == "HOST_OUTSIDE_FOOTPRINT"
                    ));
                    7
                }
            })
        })
        .bind_recipe::<Audit>(|c, asked| {
            let ids = c.get_view(asked.id).and_then(|_| match asked.incoming {
                true => c
                    .neighbor_ids_in::<Link>(asked.id, 8)
                    .map(worth_query_host::NeighborIds::into_prefix),
                false => c
                    .neighbor_ids::<Link>(asked.id, 8)
                    .map(worth_query_host::NeighborIds::into_prefix),
            });
            let ids = match asked.declines {
                true => ids.map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))?,
                false => ids.unwrap_or_default(),
            };
            Ok(ids.len() as u64)
        })
        .bind_recipe::<Single>(|c, tally| match tally {
            Tally::Node(id) => Ok(c.get_view(*id)?.map_or(0, |node| node.value)),
            Tally::Linked { id, .. } => {
                Ok(c.neighbor_ids::<Link>(*id, 8)?.into_prefix().len() as u64)
            }
            other @ (Tally::Traced { .. }
            | Tally::Keyed(_)
            | Tally::Incoming(_)
            | Tally::Drawing(..)
            | Tally::TwoHops(_)
            | Tally::Audited(_)) => unreachable!("{other:?}"),
        });
    (home.open().unwrap().0, interlude)
}

fn edit(s: &Session<Parts>, ops: Vec<BatchOp>) -> EditOut {
    s.act(Batch {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}

/// How often the total of `tally` ran to be saved for `pin`, and its value.
fn total(home: &Home<Parts>, pin: &ReadHead<Parts>, tally: &Tally) -> (u64, u64) {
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
    let seeded = edit(
        &home.session(writer).unwrap(),
        vec![
            BatchOp::Edit(EditOp::InsertNode {
                scope_raw: None,
                value: 1,
            }),
            BatchOp::Edit(EditOp::InsertNode {
                scope_raw: Some(private.get()),
                value: 8,
            }),
        ],
    );
    let (owner, hidden) = (seeded.nodes[0], seeded.nodes[1]);
    let target = EntityRef::<Node>::keyed(SCOPE, &TextKey::new("target")).unwrap();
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
                edit(
                    &s,
                    vec![BatchOp::Edit(EditOp::InsertNodeKeyed {
                        key: worth_query_decl::BoundedString::new("target").unwrap(),
                        value: 4,
                    })]
                )
                .nodes[0],
                target
            ),
            2 => {
                edit(
                    &s,
                    vec![BatchOp::Connect(ConnectOp::Relate {
                        from: owner,
                        to: target,
                    })],
                );
            }
            3 => {
                edit(
                    &s,
                    vec![BatchOp::Edit(EditOp::SetNodeValue {
                        node: hidden,
                        value: 9,
                    })],
                );
            }
            4 => {
                edit(
                    &s,
                    vec![BatchOp::Connect(ConnectOp::Unrelate {
                        from: owner,
                        to: target,
                    })],
                );
            }
            5 => grant(
                &home,
                ("reveal", reader),
                VIEWER,
                GrantTarget::Scope(private),
            ),
            6 => {
                edit(
                    &s,
                    vec![BatchOp::Edit(EditOp::SetNodeValue {
                        node: target,
                        value: 7,
                    })],
                );
            }
            7 => {
                edit(&s, vec![BatchOp::Edit(EditOp::DeleteNode { node: target })]);
            }
            _ => panic!("unknown operation"),
        }
        let [runs, value]: [u64; 2] = numbers(outcome).try_into().unwrap();
        assert_eq!(observe(&home), (runs, value), "op {op}");
        assert_eq!(observe(&home), (0, value));
    }
}

#[test]
fn a_question_records_a_missing_row_and_an_empty_relation() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, &TextKey::new("missing")).unwrap();
    assert_eq!(pin.once::<Single>(Tally::Node(id)).unwrap(), 0);
    let links = Tally::Linked {
        id,
        incoming: false,
    };
    let answer = pin.explain::<Single>(&links).unwrap();
    assert_eq!(answer.value, worth_query_decl::Answer::Answered(0));
    assert!(answer.explain().iter().any(|read|matches!(read,worth_query_host::RecordedRead::Neighbours{owner,incoming:false,limit:8,..} if *owner==id.id())));
}

#[test]
fn a_recipe_cannot_hide_a_refused_read_behind_an_answer_or_a_refusal() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, &TextKey::new("missing")).unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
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
                    Err(ref __e) if __e.code() == "HOST_OUTSIDE_FOOTPRINT")
                {
                    unexpected.push((incoming, declines, result));
                }
            }
        }
    }
    assert!(unexpected.is_empty(), "{unexpected:?}");
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .writes,
        0
    );
}

#[test]
fn a_parent_answering_around_a_childs_refused_read_cannot_save_its_fallback() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, &TextKey::new("missing")).unwrap();
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let fallback = home.save::<Total>(&pin, Tally::Audited(id));
    assert_eq!(fallback.unwrap(), 7);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .media_counters()
            .since(&before)
            .writes,
        0
    );
}

mod relationships;
