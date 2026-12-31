//! A graph of nodes, tags and two node relations, one of them identified,
//! for the graph reads to walk: cycles and self-loops are lawful, and an
//! edge may join rows of two disclosure scopes.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    WorthAction, WorthBinaryValue, WorthEntity, WorthProjection,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Acted, Confined, Draft, Error, GrantTarget, Home, Run, Session};
use worth_query_open::{HomeBuilder, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::OpsReadExt;

use super::super::fixture::{clock, grant, principal, text, EDITOR, HOME, VIEWER};

#[derive(WorthEntity)]
#[worth(name = "graph.node")]
pub struct Node {
    pub label: BoundedString<16>,
    #[worth(sensitive)]
    pub weight: i64,
}

#[derive(WorthEntity)]
#[worth(name = "graph.tag")]
pub struct Tag {
    pub name: BoundedString<16>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "graph.link", from = Node, to = Node, cross_context)]
pub struct Link;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "graph.tagged", from = Node, to = Tag, cross_context)]
pub struct Tagged;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "graph.bridge", from = Node, to = Node, cross_context, identifiable)]
pub struct Bridge {
    pub span: i64,
}

#[derive(WorthAction)]
#[worth(name = "graph.edit", writes(Node, Tag, Link, Tagged, Bridge))]
pub struct EditGraph {}

/// What a degree counts around one node.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "graph.around")]
#[repr(u8)]
pub enum Around {
    /// The labels of what it links to.
    Out(EntityRef<Node>) = 1,
    /// The nodes linked with it either way.
    Both(EntityRef<Node>) = 2,
    /// The node itself, where it exists.
    Itself(EntityRef<Node>) = 3,
    /// What it links to, one at most.
    First(EntityRef<Node>) = 4,
    /// One where it links to more than one.
    Truncated(EntityRef<Node>) = 5,
    /// One where its only target is labelled `after`.
    After(EntityRef<Node>) = 6,
    /// The length of its label.
    Labelled(EntityRef<Node>) = 7,
    /// The length of a tag's name, seeing whether another tag exists.
    Named(EntityRef<Tag>, EntityRef<Tag>) = 8,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "graph.degree", question = Around, output = u64, reads(Node::LABEL, Tag::NAME), outgoing(Link))]
pub struct Degree;

/// The nodes linked with one node either way, published as another's label.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown, name = "graph.publishing")]
pub struct Publishing {
    pub around: EntityRef<Node>,
    pub shown: EntityRef<Node>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "graph.neighbours", question = Publishing, publishes = Node::LABEL, output = u64, reads(Node::LABEL), outgoing(Link))]
pub struct Neighbours;

/// The length of the label a node's first link leads to, and one more where
/// it has others.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "graph.label_length", question = EntityRef<Node>, output = u64, memo(Node::LABEL, Node::WEIGHT), reads(Node::{LABEL, WEIGHT}), outgoing(Link))]
pub struct LabelLength;

worth_program! {
    pub struct Graph;
    name: "graph.core",
    entities: [Node, Tag],
    relations: [Link, Tagged, Bridge],
    actions: [EditGraph],
    recipes: [Degree, Neighbours, LabelLength],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The scope the reader holds nothing on.
pub const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(1);

/// The labels of nodes, read through an edge.
#[derive(Debug, Eq, PartialEq, WorthProjection)]
#[worth(of = Node)]
pub struct Label {
    pub label: BoundedString<16>,
}

fn both<W>(c: &Confined<'_, Graph, W>, node: EntityRef<Node>) -> Result<u64, Error> {
    let out = c.neighbors_many::<Link, Label>(&[node], 5)?;
    let incoming = c.neighbors_in_many::<Link, Label>(&[node], 5)?;
    Ok(count(
        out.unique_targets().len() + incoming.unique_targets().len(),
    ))
}

fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap()
}

/// `home` with every recipe the graph declares.
pub fn walked(home: HomeBuilder<Graph>) -> HomeBuilder<Graph> {
    home.bind_recipe::<Degree>(|c, around| {
        Ok(match *around {
            Around::Out(node) => {
                let batch = c.neighbors_many::<Link, Label>(&[node], 5)?;
                count(c.project_many::<Label>(batch.unique_targets())?.len())
            }
            Around::Both(node) => both(c, node)?,
            Around::Itself(node) => u64::from(c.exists(node)?),
            Around::First(node) => count(c.neighbors::<Link>(node, 1)?.steps().len()),
            Around::Truncated(node) => {
                u64::from(c.neighbors_many::<Link, Label>(&[node], 1)?.truncated())
            }
            Around::After(node) => {
                let batch = c.neighbors_many::<Link, Label>(&[node], 1)?;
                let target = batch.target(batch.unique_targets()[0]).unwrap();
                u64::from(target.label.as_str() == "after")
            }
            Around::Labelled(node) => count(c.view(node)?.label.as_str().len()),
            Around::Named(tag, other) => {
                c.exists(other)?;
                count(c.view(tag)?.name.as_str().len())
            }
        })
    })
    .bind_recipe::<Neighbours>(|c, asked| Ok(both(c, asked.around)?))
    .bind_recipe::<LabelLength>(|c, node| {
        let batch = c.neighbors_many::<Link, Label>(&[*node], 1)?;
        let target = batch.target(batch.unique_targets()[0]).unwrap();
        Ok(count(target.label.as_str().len()) + u64::from(batch.truncated()))
    })
}

/// A home on which an editor holds every scope and a reader the shared
/// one alone, with each one's session.
pub fn graph_home() -> (Home<Graph>, Session<Graph>, Session<Graph>) {
    let config = HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key());
    let home = worth_query_open::HomeBuilder::<Graph>::new(RamMedia::new(&RamDisk::new()), config);
    let home = walked(home).open().unwrap().0;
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
    mut edit: impl FnMut(&mut Draft<'_, Graph, EditGraph>) -> Result<R, Error>,
) -> R {
    (session.act(Run::fresh(session.principal(), EditGraph {}), |draft, _| {
        edit(draft)
    }))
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
