//! A graph of nodes, tags and two node relations, one of them identified,
//! for the graph reads to walk: cycles and self-loops are lawful, and an
//! edge may join rows of two disclosure scopes.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, ScopeKey,
    WorthBinaryValue, WorthEntity,
};

use worth_query_host::{Draft, Error, GrantTarget, Home, Reads, Session};
use worth_query_open::{HomeBuilder, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};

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

#[worth_query_host::action(name = "graph.seed_tags", writes(Tag))]
pub fn seed_tags(
    w: &mut Draft<'_, Graph, SeedTags>,
) -> Result<
    (
        EntityRef<Tag>,
        EntityRef<Tag>,
        EntityRef<Tag>,
        EntityRef<Tag>,
    ),
    Error,
> {
    let shared = ScopeKey::DEFAULT;
    let mut tag = |scope, name| w.in_scope(scope).insert(Tag { name: text(name) });
    Ok((
        tag(shared, "first")?,
        tag(shared, "second")?,
        tag(HIDDEN, "hidden")?,
        tag(shared, "gone")?,
    ))
}

#[worth_query_host::action(name = "graph.delete_tag", writes(Tag))]
pub fn delete_tag(w: &mut Draft<'_, Graph, DeleteTag>, tag: EntityRef<Tag>) -> Result<(), Error> {
    w.delete(tag)
}

#[worth_query_host::action(name = "graph.set_tag_name", writes(Tag::NAME))]
pub fn set_tag_name(
    w: &mut Draft<'_, Graph, SetTagName>,
    tag: EntityRef<Tag>,
    name: BoundedString<16>,
) -> Result<(), Error> {
    w.set(tag, Tag::NAME, name)
}

#[worth_query_host::action(name = "graph.insert_many_tags", writes(Tag))]
pub fn insert_many_tags(
    w: &mut Draft<'_, Graph, InsertManyTags>,
    count: u32,
    name: BoundedString<16>,
) -> Result<(), Error> {
    for _ in 0..count {
        w.insert(Tag { name: name.clone() })?;
    }
    Ok(())
}

#[worth_query_host::action(name = "graph.seed_node_and_two_tags", writes(Node, Tag))]
pub fn seed_node_and_two_tags(
    w: &mut Draft<'_, Graph, SeedNodeAndTwoTags>,
) -> Result<(EntityRef<Node>, EntityRef<Tag>, EntityRef<Tag>), Error> {
    let node = nodes_in(w, ScopeKey::DEFAULT, 1)?[0];
    Ok((
        node,
        w.insert(Tag { name: text("old") })?,
        w.insert(Tag {
            name: text("initial"),
        })?,
    ))
}

#[worth_query_host::action(name = "graph.insert_nodes", writes(Node))]
pub fn insert_nodes(
    w: &mut Draft<'_, Graph, InsertNodes>,
    scope: ScopeKey,
    count: u32,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let rows = nodes_in(w, scope, count as usize)?;
    Ok(worth_query_decl::BoundedVec::new(rows)?)
}

#[worth_query_host::action(name = "graph.relate_link", writes(Link))]
pub fn relate_link(
    w: &mut Draft<'_, Graph, RelateLink>,
    from: EntityRef<Node>,
    to: EntityRef<Node>,
) -> Result<(), Error> {
    w.relate::<Link>(from, to)
}

#[worth_query_host::action(name = "graph.unrelate_link", writes(Link))]
pub fn unrelate_link(
    w: &mut Draft<'_, Graph, UnrelateLink>,
    from: EntityRef<Node>,
    to: EntityRef<Node>,
) -> Result<(), Error> {
    w.unrelate::<Link>(from, to)
}

#[worth_query_host::action(name = "graph.retarget_link", writes(Link))]
pub fn retarget_link(
    w: &mut Draft<'_, Graph, RetargetLink>,
    source: EntityRef<Node>,
    old: EntityRef<Node>,
    new: EntityRef<Node>,
) -> Result<(), Error> {
    w.unrelate::<Link>(source, old)?;
    w.relate::<Link>(source, new)
}

#[worth_query_host::action(name = "graph.set_node_label", writes(Node))]
pub fn set_node_label(
    w: &mut Draft<'_, Graph, SetNodeLabel>,
    node: EntityRef<Node>,
    label: BoundedString<16>,
) -> Result<(), Error> {
    w.set(node, Node::LABEL, label)
}

#[worth_query_host::action(name = "graph.set_node_weight", writes(Node))]
pub fn set_node_weight(
    w: &mut Draft<'_, Graph, SetNodeWeight>,
    node: EntityRef<Node>,
    weight: i64,
) -> Result<(), Error> {
    w.set(node, Node::WEIGHT, weight)
}

#[worth_query_host::action(name = "graph.move_node_scope", writes(Node))]
pub fn move_node_scope(
    w: &mut Draft<'_, Graph, MoveNodeScope>,
    node: EntityRef<Node>,
    scope: ScopeKey,
) -> Result<(), Error> {
    w.move_scope(node, scope)
}

#[worth_query_host::action(name = "graph.seed_fifty_to_three", writes(Node, Link))]
pub fn seed_fifty_to_three(
    w: &mut Draft<'_, Graph, SeedFiftyToThree>,
) -> Result<
    (
        worth_query_decl::BoundedVec<EntityRef<Node>, 65536>,
        worth_query_decl::BoundedVec<EntityRef<Node>, 65536>,
    ),
    Error,
> {
    let sources = nodes_in(w, ScopeKey::DEFAULT, 50)?;
    let targets = nodes_in(w, ScopeKey::DEFAULT, 3)?;
    for (i, &from) in sources.iter().enumerate() {
        w.relate::<Link>(from, targets[i % 3])?;
    }
    let (v0, v1) = (sources, targets);
    Ok((
        worth_query_decl::BoundedVec::new(v0)?,
        worth_query_decl::BoundedVec::new(v1)?,
    ))
}

#[worth_query_host::action(name = "graph.seed_hidden_neighbors", writes(Node, Link))]
pub fn seed_hidden_neighbors(
    w: &mut Draft<'_, Graph, SeedHiddenNeighbors>,
    hidden: u32,
) -> Result<
    (
        worth_query_decl::BoundedVec<EntityRef<Node>, 65536>,
        worth_query_decl::BoundedVec<EntityRef<Node>, 65536>,
    ),
    Error,
> {
    let v = nodes_in(w, ScopeKey::DEFAULT, 3)?;
    let h = nodes_in(w, HIDDEN, hidden as usize)?;
    for &to in v[1..].iter().chain(&h) {
        w.relate::<Link>(v[0], to)?;
    }
    let (v0, v1) = (v, h);
    Ok((
        worth_query_decl::BoundedVec::new(v0)?,
        worth_query_decl::BoundedVec::new(v1)?,
    ))
}

#[worth_query_host::action(name = "graph.link_new_hidden", writes(Node, Link))]
pub fn link_new_hidden(
    w: &mut Draft<'_, Graph, LinkNewHidden>,
    from: EntityRef<Node>,
) -> Result<(), Error> {
    let hidden = nodes_in(w, HIDDEN, 1)?;
    w.relate::<Link>(from, hidden[0])
}

#[worth_query_host::action(name = "graph.toggle_pair_links", writes(Link))]
pub fn toggle_pair_links(
    w: &mut Draft<'_, Graph, TogglePairLinks>,
    v0: EntityRef<Node>,
    secret: EntityRef<Node>,
    v2: EntityRef<Node>,
    v3: EntityRef<Node>,
    include_secret: bool,
    add: bool,
) -> Result<(), Error> {
    if add {
        if include_secret {
            w.relate::<Link>(v0, secret)?;
        }
        w.relate::<Link>(v2, v3)
    } else {
        if include_secret {
            w.unrelate::<Link>(v0, secret)?;
        }
        w.unrelate::<Link>(v2, v3)
    }
}

#[worth_query_host::action(name = "graph.add_star_leaves", writes(Node, Link))]
pub fn add_star_leaves(
    w: &mut Draft<'_, Graph, AddStarLeaves>,
    hub: EntityRef<Node>,
    count: u32,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let group = nodes_in(w, ScopeKey::DEFAULT, count as usize)?;
    for &leaf in &group {
        w.relate::<Link>(hub, leaf)?;
        w.relate::<Link>(leaf, hub)?;
    }
    Ok(worth_query_decl::BoundedVec::new(group)?)
}

#[worth_query_host::action(name = "graph.seed_four_and_two_links", writes(Node, Link))]
pub fn seed_four_and_two_links(
    w: &mut Draft<'_, Graph, SeedFourAndTwoLinks>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let v = nodes_in(w, ScopeKey::DEFAULT, 4)?;
    w.relate::<Link>(v[0], v[1])?;
    w.relate::<Link>(v[2], v[0])?;
    Ok(worth_query_decl::BoundedVec::new(v)?)
}

#[worth_query_host::action(
    name = "graph.seed_disclosure_visible",
    writes(Node, Tag, Link, Tagged, Bridge)
)]
pub fn seed_disclosure_visible(
    w: &mut Draft<'_, Graph, SeedDisclosureVisible>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let shared = ScopeKey::DEFAULT;
    let v = nodes_in(w, shared, 5)?;
    let tag = w.in_scope(shared).insert(Tag { name: text("t") })?;
    w.relate::<Link>(v[0], v[1])?;
    w.relate::<Link>(v[1], v[2])?;
    w.relate::<Tagged>(v[0], tag)?;
    w.in_scope(shared)
        .relate_identified::<Bridge>(v[0], v[1], Bridge { span: 1 })?;
    Ok(worth_query_decl::BoundedVec::new(v)?)
}

#[worth_query_host::action(
    name = "graph.seed_disclosure_hidden",
    writes(Node, Tag, Link, Tagged, Bridge)
)]
pub fn seed_disclosure_hidden(
    w: &mut Draft<'_, Graph, SeedDisclosureHidden>,
    seen0: EntityRef<Node>,
    seen1: EntityRef<Node>,
    seen2: EntityRef<Node>,
    seen3: EntityRef<Node>,
    seen4: EntityRef<Node>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let h = nodes_in(w, HIDDEN, 3)?;
    let tag = w.in_scope(HIDDEN).insert(Tag { name: text("h") })?;
    for (from, to) in [(seen0, h[0]), (h[0], seen3), (seen1, h[1]), (h[2], seen0)] {
        w.relate::<Link>(from, to)?;
    }
    w.relate::<Tagged>(seen0, tag)?;
    w.in_scope(HIDDEN)
        .relate_identified::<Bridge>(seen2, seen4, Bridge { span: 2 })?;
    Ok(worth_query_decl::BoundedVec::new(h)?)
}

#[worth_query_host::action(ephemeral, name = "graph.seed_identified_bridge", writes(Node, Bridge))]
pub fn seed_identified_bridge(
    w: &mut Draft<'_, Graph, SeedIdentifiedBridge>,
) -> Result<
    (
        Vec<EntityRef<Node>>,
        worth_query_decl::lowering::RelationId<Bridge>,
    ),
    Error,
> {
    let mut v = nodes_in(w, ScopeKey::DEFAULT, 4)?;
    v.sort_by_key(|node| node.id());
    let id = w.relate_identified(v[0], v[1], Bridge { span: 1 })?;
    Ok((v, id))
}

#[derive(Clone, Copy, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "graph.bridge_handle")]
pub struct BridgeHandle(pub worth_query_decl::EntityId);

#[worth_query_host::action(name = "graph.set_bridge_span", writes(Bridge))]
pub fn set_bridge_span(
    w: &mut Draft<'_, Graph, SetBridgeSpan>,
    id: BridgeHandle,
    span: i64,
) -> Result<(), Error> {
    let id = worth_query_decl::lowering::RelationId::<Bridge>::new(id.0).unwrap();
    w.set_payload(id, Bridge::SPAN, span)
}

#[worth_query_host::action(name = "graph.rewire_bridge", writes(Bridge))]
pub fn rewire_bridge(
    w: &mut Draft<'_, Graph, RewireBridge>,
    id: BridgeHandle,
    from: EntityRef<Node>,
    to: EntityRef<Node>,
) -> Result<(), Error> {
    let id = worth_query_decl::lowering::RelationId::<Bridge>::new(id.0).unwrap();
    w.rewire(id, from, to)
}

#[worth_query_host::action(name = "graph.seed_hidden_diff_nodes", writes(Node))]
pub fn seed_hidden_diff_nodes(
    w: &mut Draft<'_, Graph, SeedHiddenDiffNodes>,
) -> Result<
    (
        worth_query_decl::BoundedVec<EntityRef<Node>, 65536>,
        worth_query_decl::BoundedVec<EntityRef<Node>, 65536>,
    ),
    Error,
> {
    let (v0, v1) = (nodes_in(w, ScopeKey::DEFAULT, 2)?, nodes_in(w, HIDDEN, 1)?);
    Ok((
        worth_query_decl::BoundedVec::new(v0)?,
        worth_query_decl::BoundedVec::new(v1)?,
    ))
}

#[worth_query_host::action(name = "graph.relate_hidden_diff", writes(Link, Bridge))]
pub fn relate_hidden_diff(
    w: &mut Draft<'_, Graph, RelateHiddenDiff>,
    v0: EntityRef<Node>,
    v1: EntityRef<Node>,
    h0: EntityRef<Node>,
) -> Result<(), Error> {
    w.relate::<Link>(v0, h0)?;
    w.relate::<Link>(h0, v1)?;
    w.in_scope(HIDDEN)
        .relate_identified(v0, v1, Bridge { span: 1 })?;
    Ok(())
}

#[worth_query_host::action(name = "graph.seed_two_linked", writes(Node, Link))]
pub fn seed_two_linked(
    w: &mut Draft<'_, Graph, SeedTwoLinked>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let v = nodes_in(w, ScopeKey::DEFAULT, 2)?;
    w.relate::<Link>(v[0], v[1])?;
    Ok(worth_query_decl::BoundedVec::new(v)?)
}

#[worth_query_host::action(name = "graph.seed_sorted_link", writes(Node, Link))]
pub fn seed_sorted_link(
    w: &mut Draft<'_, Graph, SeedSortedLink>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let mut v = nodes_in(w, ScopeKey::DEFAULT, 4)?;
    v[1..].sort_by_key(|id| id.id());
    w.relate::<Link>(v[0], v[1])?;
    Ok(worth_query_decl::BoundedVec::new(v)?)
}

#[worth_query_host::action(name = "graph.seed_cycle_and_loop", writes(Node, Link))]
pub fn seed_cycle_and_loop(
    w: &mut Draft<'_, Graph, SeedCycleAndLoop>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let n = nodes_in(w, ScopeKey::DEFAULT, 3)?;
    w.relate::<Link>(n[0], n[1])?;
    w.relate::<Link>(n[1], n[0])?;
    w.relate::<Link>(n[2], n[2])?;
    Ok(worth_query_decl::BoundedVec::new(n)?)
}

#[worth_query_host::action(name = "graph.seed_ladder", writes(Node, Link))]
pub fn seed_ladder(
    w: &mut Draft<'_, Graph, SeedLadder>,
    rungs: u32,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let rungs = rungs as usize;
    let n = nodes_in(w, ScopeKey::DEFAULT, 3 * rungs + 1)?;
    for rung in 0..rungs {
        let (top, left, right, next) = (
            n[3 * rung],
            n[3 * rung + 1],
            n[3 * rung + 2],
            n[3 * rung + 3],
        );
        for (from, to) in [(top, left), (top, right), (left, next), (right, next)] {
            w.relate::<Link>(from, to)?;
        }
    }
    Ok(worth_query_decl::BoundedVec::new(n)?)
}

#[worth_query_host::action(name = "graph.seed_component", writes(Node, Link, Bridge))]
pub fn seed_component(
    w: &mut Draft<'_, Graph, SeedComponent>,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Node>, 65536>, Error> {
    let shared = ScopeKey::DEFAULT;
    let n = nodes_in(w, shared, 6)?;
    w.relate::<Link>(n[0], n[1])?;
    w.in_scope(shared)
        .relate_identified::<Bridge>(n[2], n[1], Bridge { span: 1 })?;
    w.relate::<Link>(n[2], n[3])?;
    w.in_scope(shared)
        .relate_identified::<Bridge>(n[3], n[2], Bridge { span: 2 })?;
    w.relate::<Link>(n[4], n[5])?;
    Ok(worth_query_decl::BoundedVec::new(n)?)
}

fn nodes_in<A: worth_query_decl::lowering::Writes<Node>>(
    w: &mut Draft<'_, Graph, A>,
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

/// Runs `input` as `session`'s one commit.
pub fn act<A>(session: &Session<Graph>, input: A) -> A::Made
where
    Graph: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Graph, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session.act(input).unwrap()
}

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
    WalkLimit(EntityRef<Node>, u8) = 9,
}

#[worth_query_decl::question(name = "graph.degree", question = Around, output = u64, outgoing(Link),)]
pub struct Degree;

/// The nodes linked with one node either way, published as another's label.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(subject = shown, name = "graph.publishing")]
pub struct Publishing {
    pub around: EntityRef<Node>,
    pub shown: EntityRef<Node>,
}

#[worth_query_decl::question(name = "graph.neighbours", question = Publishing, publishes = Node::LABEL, output = u64, outgoing(Link))]
pub struct Neighbours;

/// The length of the label a node's first link leads to, and one more where
/// it has others.
#[worth_query_decl::question(name = "graph.label_length", question = EntityRef<Node>, output = u64, memo(Node::LABEL, Node::WEIGHT), outgoing(Link))]
pub struct LabelLength;

worth_program! {
    pub struct Graph;
    name: "graph.core",



    declare: [
        Node, Tag,
        SeedTags, DeleteTag, SetTagName, InsertManyTags, SeedNodeAndTwoTags, InsertNodes, RelateLink, UnrelateLink, RetargetLink,
        SetNodeLabel, SetNodeWeight, MoveNodeScope, SeedFiftyToThree, SeedHiddenNeighbors,
        LinkNewHidden, TogglePairLinks, AddStarLeaves, SeedFourAndTwoLinks,
        SeedDisclosureVisible, SeedDisclosureHidden, SeedIdentifiedBridge, SetBridgeSpan,
        RewireBridge, SeedHiddenDiffNodes, RelateHiddenDiff, SeedTwoLinked, SeedSortedLink,
        SeedCycleAndLoop, SeedLadder, SeedComponent,
        Degree, Neighbours, LabelLength, Link, Tagged, Bridge
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The scope the reader holds nothing on.
pub const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(1);

/// The labels of nodes, read through an edge.
#[worth_query_decl::view(of = Node)]
#[derive(Debug, Eq, PartialEq)]
pub struct Label {
    pub label: BoundedString<16>,
}

fn both<W>(c: &Reads<'_, Graph, W>, node: EntityRef<Node>) -> Result<u64, Error> {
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
            Around::WalkLimit(node, limit) => {
                u64::from(c.neighbors::<Link>(node, usize::from(limit))?.truncated())
            }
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

#[test]
fn visible_overflow_changes_a_memo_even_when_the_prefix_is_unchanged() {
    use crate::suite::one_job::{AskOnce, SaveOnce};
    for limit in [0, 1] {
        let (home, editor, reader) = graph_home();
        let rows = act(&editor, SeedSortedLink {});
        let from = rows[0];
        if limit == 0 {
            act(&editor, UnrelateLink { from, to: rows[1] });
        }
        let ask = || Around::WalkLimit(from, limit);
        assert_eq!(
            home.save::<Degree>(&reader.pin().unwrap(), ask()).unwrap(),
            0
        );
        act(&editor, LinkNewHidden { from });
        assert_eq!(reader.pin().unwrap().once::<Degree>(ask()).unwrap(), 0);
        act(&editor, RelateLink { from, to: rows[2] });
        assert_eq!(
            reader.pin().unwrap().once::<Degree>(ask()).unwrap(),
            1,
            "limit {limit}"
        );
    }
}
