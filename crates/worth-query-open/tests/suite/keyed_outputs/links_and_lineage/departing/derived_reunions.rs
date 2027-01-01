//! A terminal writer's subject is an emitted row. Reuniting its pieces
//! can change their lineage without changing a single byte of that row.
use super::*;
use worth_query_ops::{OpsConflictReviewExt, OpsReadExt};

#[derive(WorthEntity)]
#[worth(name = "demo.input")]
pub struct Input {
    pub split: bool,
    pub left: u64,
    pub right: u64,
}
#[derive(WorthEntity)]
#[worth(name = "demo.piece", disclosed_with=Input, via=input, local_key=PlanKey)]
pub struct Piece {
    pub number: u64,

    pub input: worth_query_decl::EntityRef<Input>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "demo.roles")]
#[repr(u16)]
pub enum Role {
    Member = 1,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name="demo.side", role=Role)]
pub struct Side {
    index: u64,
}
#[derive(WorthNamingScheme)]
#[worth(name="demo.names", entity=Piece, role=Role, split(Member=Side))]
pub struct Names;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="demo.held",from=Input,to=Piece,on_delete=detach)]
pub struct Held;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="demo.required",from=Input,to=Piece)]
pub struct Required;
#[worth_query_decl::listing(name="demo.pieces",from=Piece,public,order_by(number))]
pub struct Pieces;

#[derive(WorthEntity)]
#[worth(name = "demo.posting", disclosed_with=Input, via=input, local_key=PlanKey)]
pub struct Posting {
    pub split: bool,
    pub value: u64,

    pub input: worth_query_decl::EntityRef<Input>,
}
#[derive(WorthProducer)]
#[worth(name="demo.post", subject = Input, output=bool, emits(Posting), reads(Input::{LEFT, RIGHT, SPLIT}))]
pub struct Post;
#[derive(WorthProducer)]
#[worth(name="demo.partition", subject = Posting, output=bool, departing(Piece::NUMBER), emits(Piece), reads(Posting::{SPLIT, VALUE}))]
pub struct Partition;
#[worth_query_host::action(name = "demo.edit", writes(Input, Held, Required))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Demo, Edit>,
    input: EntityRef<Input>,
    left: u64,
    joined: Option<EntityRef<Piece>>,
    link_held: bool,
    link_required: bool,
) -> Result<(), Error> {
    d.set(input, Input::LEFT, left)?;
    if let Some(joined) = joined {
        if link_held {
            d.relate::<Held>(input, joined)?;
        }
        if link_required {
            d.relate::<Required>(input, joined)?;
        }
    }
    Ok(())
}

#[worth_query_host::action(name = "demo.core.insert_input", writes(Input))]
pub fn insert_input(
    d: &mut worth_query_host::Draft<'_, Demo, InsertInput>,
    scope: Option<u64>,
    split: bool,
    left: u64,
    right: u64,
) -> Result<worth_query_decl::EntityRef<Input>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Input { split, left, right }),
        None => d.insert(Input { split, left, right }),
    }
}

#[worth_query_host::action(name = "demo.core.set_input_split", writes(Input::SPLIT))]
pub fn set_input_split(
    d: &mut worth_query_host::Draft<'_, Demo, SetInputSplit>,
    row: worth_query_decl::EntityRef<Input>,
    value: bool,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Input::SPLIT, value)
}

#[worth_query_host::action(name = "demo.core.set_input_right", writes(Input::RIGHT))]
pub fn set_input_right(
    d: &mut worth_query_host::Draft<'_, Demo, SetInputRight>,
    row: worth_query_decl::EntityRef<Input>,
    value: u64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Input::RIGHT, value)
}

worth_program! {
    pub struct Demo;
    name:"demo.core",


    declare: [Input,Posting,Piece, Post,Partition, Edit, Names, Pieces, Held,Required, InsertInput, SetInputSplit, SetInputRight],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, priced: bool, calls: Arc<AtomicUsize>) -> Home<Demo> {
    let posts = calls.clone();
    worth_query_open::HomeBuilder::<Demo>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Post>(move |r, id, rows| {
            posts.fetch_add(1, Ordering::Relaxed);
            let split = r.read_field(id, Input::SPLIT)?;
            let value = if priced {
                r.read_field(id, Input::LEFT)? + r.read_field(id, Input::RIGHT)?
            } else {
                30
            };
            rows.put(PlanKey::word("post"), NewPosting { split, value })?;
            Ok(split)
        })
        .bind_row_producer::<Partition>(move |r, id, rows| {
            calls.fetch_add(1, Ordering::Relaxed);
            let split = r.read_field(id, Posting::SPLIT)?;
            let value = r.read_field(id, Posting::VALUE)?;
            let old = r.departing::<Piece>()?;
            match (split, old.as_slice()) {
                (false, []) => {
                    let whole = rows.put(PlanKey::word("whole"), NewPiece { number: value })?;
                    rows.name(
                        whole,
                        NamePlan::renewable_birth::<Names>(&PlanKey::word("root")),
                    )?;
                }
                (false, [a, b]) => {
                    let joined = rows.put(PlanKey::word("joined"), NewPiece { number: value })?;
                    rows.name(joined, NamePlan::merge(&[*a.key(), *b.key()]))?;
                }
                (true, [parent]) => {
                    for index in 1u64..=2 {
                        let key = PlanKey {
                            group: parent.key().index,
                            index,
                        };
                        let piece = rows.put(
                            key,
                            NewPiece {
                                number: index + value,
                            },
                        )?;
                        rows.name(
                            piece,
                            NamePlan::split::<Names, _>(
                                *parent.key(),
                                Role::Member,
                                Side { index },
                            ),
                        )?;
                    }
                }
                _ => {
                    for p in old {
                        rows.put(*p.key(), NewPiece { number: value })?;
                    }
                }
            }
            Ok(split)
        })
        .open()
        .unwrap()
        .0
}

type PieceHistory = EntityLineage<EntityRef<Piece>>;

fn pieces(
    v: &(impl worth_query_host::ReadSource<Demo> + OpsReadExt<Demo>),
) -> Result<Vec<PieceHistory>, Error> {
    v.as_view()
        .query(Pieces)?
        .rows()
        .iter()
        .map(|row| Ok(v.lineage_of(row.id()?)?.unwrap()))
        .collect()
}

#[derive(Clone, Copy)]
enum Reunion {
    Source,
    Target,
    SplitBeforeFork,
    TargetStillSplit,
}

fn check(
    v: &(impl worth_query_host::ReadSource<Demo> + OpsReadExt<Demo>),
    input: EntityRef<Input>,
    root: &PieceHistory,
    expected: &[PieceHistory],
    links: (bool, bool),
) -> Result<(), Error> {
    assert_eq!(pieces(v)?, expected);
    let edited = v.as_view().row(input)?;
    assert_eq!((edited.left, edited.right), (10, 20));
    for part in expected {
        assert_eq!(v.as_view().row(part.entity)?.number, 30);
    }
    if let [joined] = expected {
        assert_eq!(v.edge::<Held>(input, joined.entity)?, links.0);
        assert_eq!(v.edge::<Required>(input, joined.entity)?, links.1);
        for name in [root.name, joined.name] {
            assert_eq!(
                v.as_view().resolve_name(name, NameSelection::Exact)?,
                ResolvedName::Exact(joined.entity.id())
            );
        }
    }
    Ok(())
}

fn exercise(history: Reunion, priced: bool, links: (bool, bool)) {
    let disk = RamDisk::new();
    let home = open(&disk, priced, Arc::default());
    let owner = principal(&home, "owner", OWNER);
    let session = home.session(owner).unwrap();
    let (input, _) = session
        .act(Run::fresh(InsertInput {
            scope: None,
            split: false,
            left: 0,
            right: 0,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let set = |split| {
        session
            .act(Run::fresh(SetInputSplit {
                row: input,
                value: split,
            }))
            .and_then(Acted::executed)
            .unwrap();
    };
    let current = || pieces(&session.pin().unwrap()).unwrap();
    let root = current().remove(0);
    if matches!(history, Reunion::SplitBeforeFork) {
        set(true);
    }
    let branches = session.branches();
    let side = branches.create("cut").unwrap();
    branches.switch(side).unwrap();
    let reunite = || {
        if !matches!(history, Reunion::SplitBeforeFork) {
            set(true);
        }
        let parts = current();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.parents == [root.name]));
        set(false);
        let joined = current().remove(0);
        assert_ne!(joined.entity, root.entity);
        assert_ne!(joined.name, root.name);
        let mut parents: Vec<_> = parts.iter().map(|p| p.name).collect();
        parents.sort();
        assert_eq!(joined.parents, parents);
        joined
    };
    let source = (!matches!(history, Reunion::Target)).then(reunite);
    session
        .act(Run::fresh(Edit {
            input,
            left: 10,
            joined: source.as_ref().map(|j| j.entity),
            link_held: links.0,
            link_required: links.1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    if let Some(joined) = &source {
        assert_eq!(current(), std::slice::from_ref(joined));
        let v = session.pin().unwrap();
        assert_eq!(v.edge::<Held>(input, joined.entity).unwrap(), links.0);
        assert_eq!(v.edge::<Required>(input, joined.entity).unwrap(), links.1);
    }
    branches.switch(MAIN).unwrap();
    let expected = if matches!(history, Reunion::TargetStillSplit) {
        set(true);
        let mut parts = current();
        assert_eq!(parts.len(), 2);
        // The split assigns 31 and 32. Re-settlement writes 30 to both,
        // so the query breaks the new tie by entity ID.
        parts.sort_by_key(|part| part.entity.id());
        parts
    } else {
        vec![source.unwrap_or_else(reunite)]
    };
    session
        .act(Run::fresh(SetInputRight {
            row: input,
            value: 20,
        }))
        .and_then(Acted::executed)
        .unwrap();

    let review = branches
        .review(worth_query_host::ReviewTarget::Merge(side))
        .unwrap();
    assert!(!review.fast_forward());
    review
        .with_candidate(|v| check(v, input, &root, &expected, links))
        .unwrap();
    branches
        .ref_transaction()
        .unwrap()
        .land(review, None)
        .unwrap();
    check(&session.pin().unwrap(), input, &root, &expected, links).unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(session);
    drop(home);
    disk.crash();
    let calls = Arc::new(AtomicUsize::new(0));
    let reopened = open(&disk, priced, calls.clone());
    check(
        &reopened.session(owner).unwrap().pin().unwrap(),
        input,
        &root,
        &expected,
        links,
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn source_only_reunion_when_the_input_value_returns_to_the_fork() {
    exercise(Reunion::Source, false, (false, false));
}

#[test]
fn the_joined_piece_keeps_its_links_across_independent_edits() {
    for links in [(true, false), (true, true)] {
        exercise(Reunion::Source, false, links);
        exercise(Reunion::Source, true, links);
        exercise(Reunion::SplitBeforeFork, true, links);
    }
    exercise(Reunion::Source, true, (false, false));
}

#[test]
fn a_target_reunion_survives_an_unchanged_posting() {
    exercise(Reunion::Target, false, (false, false));
}

#[test]
fn a_target_split_survives_a_source_reunion() {
    exercise(Reunion::TargetStillSplit, false, (false, false));
}
