//! Reopen between edits so each validation must reconstruct persisted evidence.
use crate::suite::fixture::{
    config, grant, principal, Interlude, TurnedDown, Vault, EDITOR, SCOPE, VIEWER,
};
use crate::suite::lean_vectors::{definition, items, numbers, vector};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey, WorthAction,
    WorthBinaryValue, WorthEntity,
};
use worth_query_host::{
    Acted, Demanded, Draft, Error, GrantTarget, Home, PinnedSnapshot, Run, Session, SnapshotRead,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

#[derive(WorthEntity)]
#[worth(name = "parts.node")]
pub struct Node {
    value: u64,
}

#[derive(WorthEntity)]
#[worth(name="parts.child",disclosed_with=Node)]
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

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="parts.total", question=Tally, output=u64, reads(Node::VALUE, Child::PARENT, Vault::LABEL), outgoing(Link), uses(Audit), memo = none)]
pub struct Total;

/// A total that may be declined. It names no relation.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="parts.audit", question=Handling, output=u64, refusal=TurnedDown, reads(Node::VALUE), memo = none)]
pub struct Audit;

/// Links to count, and whether a refusal to is declined or taken for none.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "parts.handling")]
pub struct Handling {
    pub id: Id,
    pub incoming: bool,
    pub declines: bool,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="parts.single", question=Tally, output=u64, reads(Node::VALUE), memo = none)]
pub struct Single;

#[derive(WorthAction)]
#[worth(name = "parts.edit", writes(Node, Child, Vault))]
pub struct Edit {}

#[derive(WorthAction)]
#[worth(name = "parts.connect", writes(Link))]
pub struct Connect {}

#[derive(WorthAction)]
#[worth(name = "parts.batch", writes_from(Edit, Connect))]
pub struct Batch {}

worth_program! {
    pub struct Parts;
    name:"parts",

    declare: [Node,Child,Vault, Batch, Total, Audit, Single, Link],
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
                    let ids = c.neighbor_ids::<Link>(*owner, 8)?;
                    assert!(ids.is_empty() || ids == [*target]);
                    value(*target)? + value(*other)? + 2 * ids.len() as u64
                }
                Tally::Keyed(owner) => u64::from(c.get_child::<Child>(*owner, b"x")?.is_some()),
                Tally::TwoHops(root) => {
                    let mut paths = 0;
                    for owner in c.neighbor_ids::<Link>(*root, 64)? {
                        paths += c.neighbor_ids::<Link>(owner, 8)?.len() as u64;
                    }
                    paths
                }
                Tally::Incoming(to) => {
                    let mut total = 0;
                    for id in c.neighbor_ids_in::<Link>(*to, 8)? {
                        total += c.get_row(id)?.unwrap().value;
                    }
                    total
                }
                Tally::Linked { id, incoming } => match incoming {
                    true => c.neighbor_ids_in::<Link>(*id, 8)?.len() as u64,
                    false => c.neighbor_ids::<Link>(*id, 8)?.len() as u64,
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
            let ids = match asked.incoming {
                true => c.neighbor_ids_in::<Link>(asked.id, 8),
                false => c.neighbor_ids::<Link>(asked.id, 8),
            };
            let ids = match asked.declines {
                true => ids.map_err(|_| Demanded::Refused(TurnedDown::Because { code: 1 }))?,
                false => ids.unwrap_or_default(),
            };
            Ok(ids.len() as u64)
        })
        .bind_recipe::<Single>(|c, tally| match tally {
            Tally::Node(id) => Ok(c.get_view(*id)?.map_or(0, |node| node.value)),
            Tally::Linked { id, .. } => Ok(c.neighbor_ids::<Link>(*id, 8)?.len() as u64),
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
    mut f: impl FnMut(&mut Draft<'_, Parts, Batch>) -> Result<T, Error>,
) -> T {
    s.act(Run::fresh(s.principal(), Batch {}), |draft, _| f(draft))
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
    assert!(matches!(denied, Err(ref e) if e.code() == "HOST_OUTSIDE_FOOTPRINT"));
}

#[test]
fn a_recipe_cannot_hide_a_refused_read_behind_an_answer_or_a_refusal() {
    let home = open(&RamDisk::new());
    let reader = principal(&home, "reader", VIEWER);
    let pin = home.session(reader).unwrap().pin().unwrap();
    let id = Id::keyed(SCOPE, b"missing");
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
    let id = Id::keyed(SCOPE, b"missing");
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
