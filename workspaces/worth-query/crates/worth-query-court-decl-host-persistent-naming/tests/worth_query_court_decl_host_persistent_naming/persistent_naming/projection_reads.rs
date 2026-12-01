//! A projection reader resolves held names at its one committed snapshot, on a
//! Memory and a Directory Home: live, split, retired and unborn ones.
use super::outputs::{birth, keys, named, piece, read, sculpt, World};
use super::*;
use sculpt::{Plan, Step};
use worth_query_decl::facade::application_naming::{
    NameCandidate, NameResolutionDenial, NameSelection, ResolvedName, WorthQueryName,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::application_naming::{
    ExecutionNameResolveDenial, WorthQueryDecisionNameResolution,
};
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

type Reader<'run> = WorthQueryApplicationInvariantProjectionReader<'run, Schema>;

/// What a reader makes of a held name, records read back by their keys.
#[derive(Debug, Eq, PartialEq)]
enum Answer {
    Exact(String),
    Plural(Vec<String>),
    Retired,
    /// Each candidate and the keys of the models that own it.
    Ambiguous(Vec<(WorthQueryName<Member>, Vec<String>)>),
    Unknown,
}

fn exact(key: &str) -> Answer {
    Answer::Exact(key.to_owned())
}

fn member_key(
    reader: &mut Reader<'_>,
    member: &WorthQueryInvariantEntityIdentity<Schema, Member>,
) -> String {
    let key = select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey");
    reader
        .field(member, key)
        .expect("a resolved member reads its fields")
}

fn answer(
    reader: &mut Reader<'_>,
    name: WorthQueryName<Member>,
    selection: &NameSelection,
) -> Answer {
    let resolved: WorthQueryDecisionNameResolution<Schema, Member> = reader
        .resolve(&name, selection)
        .expect("the snapshot admits the read");
    match resolved {
        Ok(ResolvedName::Exact(member)) => Answer::Exact(member_key(reader, &member)),
        Ok(ResolvedName::Plural(members)) => {
            let mut keys: Vec<_> = members
                .iter()
                .map(|member| member_key(reader, member))
                .collect();
            keys.sort();
            Answer::Plural(keys)
        }
        Ok(ResolvedName::Retired { .. }) => Answer::Retired,
        Err(ExecutionNameResolveDenial::Resolution(NameResolutionDenial::Ambiguous {
            candidates,
        })) => Answer::Ambiguous(
            candidates
                .iter()
                .map(|candidate: &NameCandidate<Member, _>| {
                    let owners = candidate.owners().iter().map(|owner| {
                        reader
                            .field(owner, ModelFactsRow::select_modelkey())
                            .expect("an owner reads its fields")
                    });
                    (candidate.name(), owners.collect())
                })
                .collect(),
        ),
        Err(ExecutionNameResolveDenial::Resolution(NameResolutionDenial::UnknownName)) => {
            Answer::Unknown
        }
        Err(refusal) => panic!("an unforeseen refusal: {refusal:?}"),
    }
}

impl World {
    /// What `read` makes of this Home's committed state.
    fn projected<T>(&self, read: impl FnOnce(&mut Reader<'_>) -> T) -> T {
        let projection = self.host.home().retain_invariant_projection_authority();
        self.host
            .with_host_advancement(|phase| {
                projection
                    .project(&phase, read, ExecutionAllocationPolicy::SystemAllocation)
                    .expect("the committed state projects")
                    .into_parts()
                    .0
            })
            .expect("the host advances")
    }

    fn answers(&self, names: &[(WorthQueryName<Member>, NameSelection)]) -> Vec<Answer> {
        self.projected(|reader| {
            names
                .iter()
                .map(|(name, selection)| answer(reader, *name, selection))
                .collect()
        })
    }
}

/// The seeded world on each kind of Home.
pub(crate) fn homes() -> [World; 2] {
    [
        World::open_memory(),
        World::open_directory(world::home::location()),
    ]
}

/// `body` and the `tool` that will cut it, each under its own occurrence.
/// `token` keys what the probe observes, for the calling test alone.
pub(crate) fn authored(world: &World, token: &str) -> [WorthQueryName<Member>; 2] {
    world.committed(
        token,
        Plan {
            creates: keys(&["body", "tool"]),
            steps: vec![
                Step::Birth("body".into(), birth("projection-body", "authored")),
                Step::Birth("tool".into(), birth("projection-tool", "authored")),
            ],
            ..Plan::default()
        },
    );
    let observed = world.probe(token, &["body", "tool"], 0);
    [named(&observed, "body"), named(&observed, "tool")]
}

/// Splits `body` by `tool` into `left`, which model `a` owns, and `right`,
/// which model `b` owns; returns their names.
pub(crate) fn split(
    world: &World,
    token: &str,
    tool: WorthQueryName<Member>,
) -> [WorthQueryName<Member>; 2] {
    let token = format!("{token}-split");
    world.committed(
        &token,
        Plan {
            reads: keys(&["body"]),
            deletes: keys(&["body"]),
            creates: keys(&["left", "right"]),
            owners: vec![("right".into(), "b".into())],
            steps: vec![Step::Split(
                read("body"),
                vec![
                    ("left".into(), piece("projection-cut", 1, Some(tool))),
                    ("right".into(), piece("projection-cut", 2, Some(tool))),
                ],
            )],
            ..Plan::default()
        },
    );
    let observed = world.probe(&token, &["left", "right"], 1);
    [named(&observed, "left"), named(&observed, "right")]
}

#[test]
fn a_projection_resolves_a_live_name_to_the_record_that_carries_it() {
    for world in homes() {
        let [body, _] = authored(&world, "projection-live");
        world.projected(|reader| {
            let key =
                select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey");
            let member = reader
                .resolve_entity(key, "body".to_owned())
                .expect("`body` is live");
            for selection in [NameSelection::Exact, NameSelection::AllDescendants] {
                let resolved = reader
                    .resolve(&body, &selection)
                    .expect("the snapshot admits the read");
                assert_eq!(
                    resolved,
                    Ok(ResolvedName::Exact(member.clone())),
                    "{selection:?}"
                );
            }
        });
    }
}

#[test]
fn a_projection_resolves_a_split_name_as_its_selection_asks() {
    for world in homes() {
        let [body, tool] = authored(&world, "projection-choice");
        let [left, right] = split(&world, "projection-choice", tool);
        let answers = world.answers(&[
            (body, NameSelection::Exact),
            (body, NameSelection::AllDescendants),
            (left, NameSelection::Exact),
            (tool, NameSelection::Exact),
        ]);
        let mut candidates = vec![(left, keys(&["a"])), (right, keys(&["b"]))];
        candidates.sort_by_key(|(name, _)| *name);
        assert_eq!(
            answers,
            [
                Answer::Ambiguous(candidates),
                Answer::Plural(keys(&["left", "right"])),
                exact("left"),
                exact("tool"),
            ]
        );
    }
}

#[test]
fn a_projection_tells_a_retired_name_from_one_never_born() {
    // Born only in this neighbouring world.
    let neighbour = World::install();
    neighbour.committed(
        "projection-neighbour",
        coupled::candidate::created("elsewhere", "projection-elsewhere"),
    );
    let elsewhere = neighbour.names("projection-neighbour", &["elsewhere"], 0)[0];
    for world in homes() {
        let [body, tool] = authored(&world, "projection-ended");
        world.committed(
            "projection-retired",
            coupled::candidate::retired("body", body),
        );
        let answers = world.answers(&[
            (body, NameSelection::Exact),
            (body, NameSelection::AllDescendants),
            (elsewhere, NameSelection::Exact),
            (tool, NameSelection::Exact),
        ]);
        assert_eq!(
            answers,
            [
                Answer::Retired,
                Answer::Retired,
                Answer::Unknown,
                exact("tool")
            ]
        );
    }
}

#[test]
fn a_reopened_directory_resolves_the_names_its_journal_and_checkpoint_hold() {
    let mut world = World::open_directory(world::home::location());
    let [body, tool] = authored(&world, "projection-reopen");
    let held = [
        (body, NameSelection::Exact),
        (body, NameSelection::AllDescendants),
        (tool, NameSelection::Exact),
    ];
    world.checkpoint();
    split(&world, "projection-reopen", tool);
    let before = world.answers(&held);
    assert_eq!(before[1], Answer::Plural(keys(&["left", "right"])));
    world.crash_and_reopen();
    assert_eq!(world.answers(&held), before);
}
