//! Members placed along every path of an assembly, and the pairs of placed
//! members that stand close, priced for who may read costs.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::lowering::*;
use worth_query_decl::*;
use worth_query_host::{Draft, Error, Home};
use worth_query_open::{Below, HomeConfig, RamDisk, RamMedia, Reached};

#[derive(WorthEntity)]
#[worth(name = "works.container")]
pub struct Container {
    pub label: u64,
}

#[derive(WorthEntity)]
#[worth(name = "works.root")]
pub struct Root {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
}

#[derive(WorthEntity)]
#[worth(name = "works.member")]
pub struct Member {
    #[worth(weak_ref = "membership")]
    pub container: EntityRef<Container>,
    pub label: u64,
    pub offset: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthEntity)]
#[worth(name = "works.recipe")]
pub struct Recipe {
    #[worth(public_projection)]
    pub weight: i64,
    pub steps: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "works.inner", from = Member, to = Container, max_out = 1, cross_context)]
pub struct Inner {}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "works.supplied", from = Member, to = Recipe, max_out = 1, cross_context)]
pub struct Supplied {}

#[derive(WorthIndex)]
#[worth(name = "works.members", on = Member, ordered(container))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(name = "works.placed", key(root), witnessed_by(path))]
pub struct Placed {
    pub root: EntityRef<Root>,
    pub member: EntityRef<Member>,
    /// The labels from the root down to the member, folded.
    pub trail: u64,
    pub pose: i64,
    pub area: SpatialBox<3>,
}

#[derive(WorthIndex)]
#[worth(name = "works.areas", on = Placed, spatial(root; area))]
pub struct Areas;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "works.unplaced")]
pub enum Unplaced {
    #[worth(say = "no pose")]
    NoPose,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "works.apart")]
pub enum Apart {
    #[worth(say = "no fit")]
    NoFit,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "works.unpriced")]
pub enum Unpriced {
    #[worth(say = "no price")]
    NoPrice,
}

#[derive(WorthPathProducer)]
#[worth(
    name = "works.place", refusal = Unplaced, root = Root, start = Root::CONTAINER, inward = Inner,
    steps = Members, row = Placed, max_depth = 16,
    reads(Member::OFFSET, Member::LABEL), linked(Supplied, Recipe::WEIGHT)
)]
pub struct Place;

#[derive(WorthSettledRow)]
#[worth(name = "works.close", key(left, right), witnessed_by(left, right))]
pub struct Close {
    pub left: SettledRef<Placed>,
    pub right: SettledRef<Placed>,
    pub weight: i64,
    #[worth(sensitive)]
    pub price: Detailed<i64, Unpriced>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(reads(Member::COST, Placed::MEMBER))]
pub struct FindCloseDetail;

#[derive(WorthPairProducer)]
#[worth(
    name = "works.find_close", refusal = Apart, left = Areas, right = Areas, row = Close, pad = 1.0,
    reads(Placed::POSE, Placed::MEMBER), detail = FindCloseDetail,
    linked(Supplied, Recipe::WEIGHT)
)]
pub struct FindClose;

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "works.recipe_seed")]
pub struct RecipeSeed {
    pub id: u32,
    pub scope: u8,
    pub weight: i64,
    pub steps: i64,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "works.member_seed")]
pub struct MemberSeed {
    pub id: u32,
    pub container: u8,
    pub scope: u8,
    pub offset: i64,
    pub cost: i64,
    pub inner: Option<u8>,
    pub recipe: Option<u32>,
}

fn owned_scope(scope: u8) -> ScopeKey {
    ScopeKey::__from_raw_storage(91 + u64::from(scope))
}

pub type FilledAssembly = (
    Vec<EntityRef<Container>>,
    Vec<EntityRef<Root>>,
    Vec<(usize, EntityRef<Recipe>)>,
    Vec<(usize, EntityRef<Member>)>,
);

#[worth_query_host::action(
    ephemeral,
    name = "works.fill_assembly",
    writes(Container, Root, Member, Recipe, Inner, Supplied)
)]
pub fn fill_assembly(
    d: &mut Draft<'_, Works, FillAssembly>,
    containers_count: u8,
    roots_count: u8,
    recipes: BoundedVec<RecipeSeed, 32>,
    members: BoundedVec<MemberSeed, 64>,
) -> Result<FilledAssembly, Error> {
    let common_scope = ScopeKey::__from_raw_storage(90);
    let mut containers = Vec::with_capacity(usize::from(containers_count));
    for label in 0..u64::from(containers_count) {
        containers.push(d.in_scope(common_scope).insert(Container { label })?);
    }
    let mut roots = Vec::with_capacity(usize::from(roots_count));
    for &container in containers.iter().take(usize::from(roots_count)) {
        roots.push(d.in_scope(common_scope).insert(Root { container })?);
    }
    let mut recipe_ids = std::collections::BTreeMap::new();
    let mut recipe_list = Vec::with_capacity(recipes.as_slice().len());
    for r in recipes.as_slice() {
        let row = d.in_scope(owned_scope(r.scope)).insert(Recipe {
            weight: r.weight,
            steps: r.steps,
        })?;
        recipe_ids.insert(r.id as usize, row);
        recipe_list.push((r.id as usize, row));
    }
    let mut member_list = Vec::with_capacity(members.as_slice().len());
    for m in members.as_slice() {
        let row = d.in_scope(owned_scope(m.scope)).insert(Member {
            container: containers[usize::from(m.container)],
            label: u64::from(m.id),
            offset: m.offset,
            cost: m.cost,
        })?;
        if let Some(inner) = m.inner {
            d.relate::<Inner>(row, containers[usize::from(inner)])?;
        }
        if let Some(recipe) = m.recipe {
            d.relate::<Supplied>(row, recipe_ids[&(recipe as usize)])?;
        }
        member_list.push((m.id as usize, row));
    }
    Ok((containers, roots, recipe_list, member_list))
}

#[worth_query_host::action(name = "works.insert_member", writes(Member, Inner, Supplied))]
pub fn insert_member(
    d: &mut Draft<'_, Works, InsertMember>,
    scope: u8,
    container: EntityRef<Container>,
    label: u64,
    offset: i64,
    cost: i64,
    inner: Option<EntityRef<Container>>,
    recipe: Option<EntityRef<Recipe>>,
) -> Result<EntityRef<Member>, Error> {
    let row = d.in_scope(owned_scope(scope)).insert(Member {
        container,
        label,
        offset,
        cost,
    })?;
    if let Some(inner) = inner {
        d.relate::<Inner>(row, inner)?;
    }
    if let Some(recipe) = recipe {
        d.relate::<Supplied>(row, recipe)?;
    }
    Ok(row)
}

#[worth_query_host::action(name = "works.set_member_offset", writes(Member::OFFSET))]
pub fn set_member_offset(
    d: &mut Draft<'_, Works, SetMemberOffset>,
    member: EntityRef<Member>,
    offset: i64,
) -> Result<(), Error> {
    d.set(member, Member::OFFSET, offset)
}

#[worth_query_host::action(name = "works.set_member_cost", writes(Member::COST))]
pub fn set_member_cost(
    d: &mut Draft<'_, Works, SetMemberCost>,
    member: EntityRef<Member>,
    cost: i64,
) -> Result<(), Error> {
    d.set(member, Member::COST, cost)
}

#[worth_query_host::action(name = "works.move_member_scope", writes(Member))]
pub fn move_member_scope(
    d: &mut Draft<'_, Works, MoveMemberScope>,
    member: EntityRef<Member>,
    scope: u8,
) -> Result<(), Error> {
    d.move_scope(member, owned_scope(scope))
}

#[worth_query_host::action(name = "works.delete_member", writes(Member))]
pub fn delete_member(
    d: &mut Draft<'_, Works, DeleteMember>,
    member: EntityRef<Member>,
) -> Result<(), Error> {
    d.delete(member)
}

#[worth_query_host::action(name = "works.set_recipe_weight", writes(Recipe::WEIGHT))]
pub fn set_recipe_weight(
    d: &mut Draft<'_, Works, SetRecipeWeight>,
    recipe: EntityRef<Recipe>,
    weight: i64,
) -> Result<(), Error> {
    d.set(recipe, Recipe::WEIGHT, weight)
}

#[worth_query_host::action(name = "works.set_recipe_steps", writes(Recipe::STEPS))]
pub fn set_recipe_steps(
    d: &mut Draft<'_, Works, SetRecipeSteps>,
    recipe: EntityRef<Recipe>,
    steps: i64,
) -> Result<(), Error> {
    d.set(recipe, Recipe::STEPS, steps)
}

#[worth_query_host::action(name = "works.nest_member", writes(Inner))]
pub fn nest_member(
    d: &mut Draft<'_, Works, NestMember>,
    member: EntityRef<Member>,
    all_containers: BoundedVec<EntityRef<Container>, 16>,
    to: Option<EntityRef<Container>>,
) -> Result<(), Error> {
    for container in all_containers.as_slice() {
        d.unrelate::<Inner>(member, *container)?;
    }
    to.map_or(Ok(()), |to| d.relate::<Inner>(member, to))
}

#[worth_query_host::action(name = "works.supply_member", writes(Supplied))]
pub fn supply_member(
    d: &mut Draft<'_, Works, SupplyMember>,
    member: EntityRef<Member>,
    all_recipes: BoundedVec<EntityRef<Recipe>, 32>,
    to: Option<EntityRef<Recipe>>,
) -> Result<(), Error> {
    for recipe in all_recipes.as_slice() {
        d.unrelate::<Supplied>(member, *recipe)?;
    }
    to.map_or(Ok(()), |to| d.relate::<Supplied>(member, to))
}

worth_program! {
    pub struct Works;
    name: "works.program",
    declare: [
        FindClose,
        Members,
        Areas,
        Container,
        Root,
        Member,
        Recipe,
        Placed,
        Close,
        FillAssembly,
        InsertMember,
        SetMemberOffset,
        SetMemberCost,
        MoveMemberScope,
        DeleteMember,
        SetRecipeWeight,
        SetRecipeSteps,
        NestMember,
        SupplyMember,
        Place,
        Inner,
        Supplied,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Two members whose poses add up to a multiple of this fit nowhere.
const UNFIT: i64 = 7;

pub fn point(pose: i64) -> SpatialBox<3> {
    SpatialBox::new([pose as f64; 3], [pose as f64; 3]).expect("a point")
}

pub fn open(disk: &RamDisk, config: HomeConfig, runs: &Arc<AtomicUsize>) -> Home<Works> {
    let [placed, paired, priced] = [runs.clone(), runs.clone(), runs.clone()];
    worth_query_open::HomeBuilder::<Works>::new(RamMedia::new(disk), config)
        .bind_path_producer::<Place>(move |reads, at| {
            placed.fetch_add(1, Ordering::Relaxed);
            let offset = reads.read_field(at.step, Member::OFFSET)?;
            if offset < 0 {
                return Err(Unplaced::NoPose.into());
            }
            let weight = reads.linked_field::<Supplied, _, _>(at.step, Recipe::WEIGHT)?;
            let (above, trail) = at.parent.map_or((0, 1), |p| (p.pose, p.trail));
            let label = reads.read_field(at.step, Member::LABEL)?;
            let pose = above + offset + weight.unwrap_or(0);
            let row = PlacedOpen {
                member: at.step,
                trail: trail.wrapping_mul(1_009).wrapping_add(label),
                pose,
                area: point(pose),
            };
            let below = Below::Declared;
            Ok(Some(Reached { row, below }))
        })
        .bind_pair_producer::<FindClose>(
            move |reads, left, right| {
                paired.fetch_add(1, Ordering::Relaxed);
                let (mut poses, mut weight) = (0, 0);
                for end in [left, right] {
                    poses += reads.read_field(end, Placed::POSE)?;
                    let member = reads.read_field(end, Placed::MEMBER)?;
                    let own = reads.linked_field::<Supplied, _, _>(member, Recipe::WEIGHT)?;
                    weight += own.unwrap_or(0);
                }
                match poses % UNFIT {
                    0 => Err(Apart::NoFit.into()),
                    // Some neighbours are not worth a row.
                    1 => Ok(None),
                    _ => Ok(Some(CloseOpen { weight })),
                }
            },
            Box::new(move |reads, left, right, _| {
                priced.fetch_add(1, Ordering::Relaxed);
                let mut price = 0;
                for end in [left, right] {
                    let member = reads.read_field(end, Placed::MEMBER)?;
                    let cost = reads.read_field(member, Member::COST)?;
                    if cost < 0 {
                        return Err(Unpriced::NoPrice.into());
                    }
                    price += cost;
                }
                Ok(price)
            }),
        )
        .open()
        .expect("the works open")
        .0
}
