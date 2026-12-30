//! A graph of nodes, tags and two node relations, one of them identified,
//! for the graph reads to walk: cycles and self-loops are lawful, and an
//! edge may join rows of two disclosure scopes.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction,
    WorthSchema,
};
use worth_query_host::{
    Acted, Draft, Error, GrantTarget, Home, HomeConfig, RamDisk, RamMedia, Run, ScopeKey, Session,
};

use super::super::fixture::{clock, grant, principal, text, EDITOR, HOME, VIEWER};

#[derive(WorthSchema)]
#[worth(entity = "graph.node")]
pub struct Node {
    pub label: BoundedString<16>,
    #[worth(sensitive)]
    pub weight: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "graph.tag")]
pub struct Tag {
    pub name: BoundedString<16>,
}

#[derive(WorthSchema)]
#[worth(relation = "graph.link", from = Node, to = Node, cross_context)]
pub struct Link;

#[derive(WorthSchema)]
#[worth(relation = "graph.tagged", from = Node, to = Tag, cross_context)]
pub struct Tagged;

#[derive(WorthSchema)]
#[worth(relation = "graph.bridge", from = Node, to = Node, cross_context, identifiable)]
pub struct Bridge {
    pub span: i64,
}

#[derive(WorthAction)]
#[worth(action = "graph.edit", writes(Node, Tag, Link, Tagged, Bridge))]
pub struct EditGraph {}

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer = "graph.degree", evaluation = fresh, output = u64, reads(Node::LABEL, Tag::NAME), outgoing(Link))]
pub struct Degree;

#[derive(worth_query_decl::WorthProducer)]
#[worth(producer = "graph.label_length", evaluation = fresh, output = u64, memo(Node::LABEL, Node::WEIGHT), reads(Node::{LABEL, WEIGHT}), outgoing(Link))]
pub struct LabelLength;

worth_program! {
    pub struct Graph;
    name: "graph.core",
    entities: [Node, Tag],
    relations: [Link, Tagged, Bridge],
    actions: [EditGraph],
    producers: [Degree, LabelLength],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The scope the reader holds nothing on.
pub const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(1);

/// A home on which an editor holds every scope and a reader the shared
/// one alone, with each one's session.
pub fn graph_home() -> (Home<Graph>, Session<Graph>, Session<Graph>) {
    let config = HomeConfig::new(HOME, clock(), worth_query_host::CursorKey::new([7; 32]));
    let (home, _) = Home::<Graph>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let editor = principal(&home, "editor", EDITOR);
    grant(
        &home,
        ("editor@hidden", editor),
        EDITOR,
        GrantTarget::Scope(HIDDEN),
    );
    let editor = home.session(editor).unwrap();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    (home, editor, reader)
}

/// Runs `edit` as `session`'s one commit.
pub fn edit<R>(
    session: &Session<Graph>,
    edit: impl FnMut(&mut Draft<'_, Graph, EditGraph>) -> Result<R, Error>,
) -> R {
    (session.act::<EditGraph, _>(Run::Fresh, session.principal(), None, edit))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// Inserts `count` nodes labelled by their index into `scope`, weighing
/// ten times it.
pub fn nodes(
    w: &mut Draft<'_, Graph, EditGraph>,
    scope: ScopeKey,
    count: usize,
) -> Result<Vec<EntityRef<Node>>, Error> {
    (0..count)
        .map(|at| {
            let weight = i64::try_from(at).unwrap() * 10;
            let label = text(&format!("n{at}"));
            w.in_scope(scope).insert(Node { label, weight })
        })
        .collect()
}
