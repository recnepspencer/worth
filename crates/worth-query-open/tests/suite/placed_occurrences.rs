//! A library owns definitions and settles a solid state for each; designs
//! place occurrences of them. An occurrence's placed volume, and whether
//! main may hold it released, both follow the solid state's public
//! projections across the owners, and nothing else of it.

mod cross_owner_gates;
mod fan_out;
mod projected_twins;
mod settled_summaries;

use crate::suite::fixture::Ordinal;
use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, Follow, WorthBranchPolicy, WorthGate, WorthProducer,
};
use worth_query_decl::FollowPath;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Landing, ProducerRefusal, RebacPolicy, RefMove,
    Scope, ScopeKey, ScopeRows, SpatialBox, Violation, WorthBranch, WorthEntity, WorthIndex,
    WorthProducer,
};
use worth_query_host::{Draft, Error, GrantTarget, Home, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, grant, EDITED_ELSEWHERE, OWNER, SCOPE};

/// Where the library keeps its definitions; designs live in [`SCOPE`].
const LIBRARY: ScopeKey = EDITED_ELSEWHERE[0];

#[derive(WorthEntity)]
#[worth(name = "fleet.definition")]
pub struct Definition {
    /// None is unsolved; 1 is solved but not yet ready; 0 cannot be.
    pub size: Option<u64>,
    pub recipe: u64,
}

#[derive(WorthEntity)]
#[worth(name = "fleet.solid_state", disclosed_with=Definition, via=definition, local_key=Ordinal)]
pub struct SolidState {
    #[worth(public_projection)]
    pub bounds: SpatialBox<3>,
    #[worth(public_projection)]
    pub ready: bool,
    pub derivation: u64,

    pub definition: worth_query_decl::EntityRef<Definition>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fleet.state_of", from = SolidState, to = Definition, max_out = 1, max_in = 1)]
pub struct StateOf;

#[derive(WorthEntity)]
#[worth(name = "fleet.assembly")]
pub struct Assembly {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "fleet.occurrence", disclosed_with = Assembly)]
pub struct Occurrence {
    pub assembly: EntityRef<Assembly>,
    pub number: u64,
    pub x: i64,
    pub released: bool,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fleet.instantiates", from = Occurrence, to = Definition, max_out = 1, cross_context)]
pub struct Instantiates;

#[derive(WorthEntity)]
#[worth(name = "fleet.placed", disclosed_with = Assembly, via=assembly, local_key=Ordinal)]
pub struct Placed {
    pub assembly: EntityRef<Assembly>,
    pub number: u64,
    #[worth(public_projection)]
    pub ready: u64,
    pub bounds: SpatialBox<3>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fleet.placement_of", from = Placed, to = Occurrence, max_out = 1, max_in = 1)]
pub struct PlacementOf;

/// A drawing of one occurrence, in any design, stating its readiness.
#[derive(WorthEntity)]
#[worth(name = "fleet.sheet")]
pub struct Sheet {
    pub ready: u64,
}

#[derive(WorthEntity)]
#[worth(name = "fleet.stamp", disclosed_with=Sheet, via=sheet, local_key=Ordinal)]
pub struct Stamp {
    pub ready: u64,

    pub sheet: worth_query_decl::EntityRef<Sheet>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fleet.shows", from = Sheet, to = Occurrence, max_out = 1, cross_context)]
pub struct Shows;

#[derive(WorthIndex)]
#[worth(name = "fleet.volumes", on = Placed, spatial(bounds))]
pub struct Volumes;

#[derive(WorthIndex)]
#[worth(name = "fleet.readiness", on = Placed, ordered(ready))]
pub struct Readiness;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "fleet.unsolved")]
pub enum Unsolved {
    #[worth(say = "no solid of size 0")]
    Empty,
}

#[derive(WorthProducer)]
#[worth(name = "fleet.solve", refusal = Unsolved, subject = Definition, output = bool, emits(SolidState, StateOf), reads(Definition::{RECIPE, SIZE}))]
pub struct Solve;

#[derive(WorthProducer)]
#[worth(name = "fleet.place", subject = Occurrence, output = bool, linked(Instantiates, StateOf, SolidState::BOUNDS), linked(Instantiates, StateOf, SolidState::READY), emits(Placed, PlacementOf), reads(Occurrence::{NUMBER, X}))]
pub struct Place;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "fleet.undrawn")]
pub enum Undrawn {
    #[worth(say = "the sheet is out of date")]
    OutOfDate,
}

/// Stamps a sheet stating what the placement it shows holds, which itself
/// follows a solid state.
#[derive(WorthProducer)]
#[worth(name = "fleet.draw", refusal = Undrawn, subject = Sheet, output = bool, linked(Shows, PlacementOf, Placed::READY), emits(Stamp), reads(Sheet::READY))]
pub struct Draw;

#[worth_query_host::action(name = "fleet.define_part", writes(Definition))]
pub fn define_part(
    w: &mut Draft<'_, Fleet, DefinePart>,
    size: Option<u64>,
    recipe: u64,
) -> Result<EntityRef<Definition>, Error> {
    w.in_scope(LIBRARY).insert(Definition { size, recipe })
}

#[worth_query_host::action(name = "fleet.insert_assembly", writes(Assembly))]
pub fn insert_assembly(
    w: &mut Draft<'_, Fleet, InsertAssembly>,
) -> Result<EntityRef<Assembly>, Error> {
    w.in_scope(SCOPE).insert(Assembly { number: 1 })
}

#[worth_query_host::action(name = "fleet.instantiate", writes(Occurrence, Instantiates))]
pub fn instantiate_part(
    w: &mut Draft<'_, Fleet, InstantiatePart>,
    assembly: EntityRef<Assembly>,
    number: u64,
    definition: EntityRef<Definition>,
) -> Result<EntityRef<Occurrence>, Error> {
    insert_occurrence(w, assembly, number, definition)
}

#[worth_query_host::action(
    name = "fleet.define_and_instantiate",
    writes(Definition, Occurrence, Instantiates)
)]
pub fn define_and_instantiate(
    w: &mut Draft<'_, Fleet, DefineAndInstantiate>,
    assembly: EntityRef<Assembly>,
    size: Option<u64>,
    number: u64,
    release: bool,
) -> Result<(EntityRef<Definition>, EntityRef<Occurrence>), Error> {
    let part = w.in_scope(LIBRARY).insert(Definition { size, recipe: 7 })?;
    let occ = insert_occurrence(w, assembly, number, part)?;
    if release {
        w.set(occ, Occurrence::RELEASED, true)?;
    }
    Ok((part, occ))
}

#[worth_query_host::action(name = "fleet.resize_def", writes(Definition))]
pub fn resize_def(
    w: &mut Draft<'_, Fleet, ResizeDef>,
    definition: EntityRef<Definition>,
    size: Option<u64>,
) -> Result<(), Error> {
    w.set(definition, Definition::SIZE, size)
}

#[worth_query_host::action(name = "fleet.set_recipe", writes(Definition))]
pub fn set_recipe(
    w: &mut Draft<'_, Fleet, SetRecipe>,
    definition: EntityRef<Definition>,
    recipe: u64,
) -> Result<(), Error> {
    w.set(definition, Definition::RECIPE, recipe)
}

#[worth_query_host::action(name = "fleet.set_released", writes(Occurrence))]
pub fn set_released(
    w: &mut Draft<'_, Fleet, SetReleased>,
    occurrence: EntityRef<Occurrence>,
    released: bool,
) -> Result<(), Error> {
    w.set(occurrence, Occurrence::RELEASED, released)
}

#[worth_query_host::action(name = "fleet.retarget_occ", writes(Instantiates))]
pub fn retarget_occ(
    w: &mut Draft<'_, Fleet, RetargetOcc>,
    occurrence: EntityRef<Occurrence>,
    old: EntityRef<Definition>,
    new: EntityRef<Definition>,
) -> Result<(), Error> {
    w.unrelate::<Instantiates>(occurrence, old)?;
    w.relate::<Instantiates>(occurrence, new)
}

#[worth_query_host::action(name = "fleet.unrelate_occ", writes(Instantiates))]
pub fn unrelate_occ(
    w: &mut Draft<'_, Fleet, UnrelateOcc>,
    occurrence: EntityRef<Occurrence>,
    definition: EntityRef<Definition>,
) -> Result<(), Error> {
    w.unrelate::<Instantiates>(occurrence, definition)
}

#[worth_query_host::action(name = "fleet.release_and_resize", writes(Occurrence, Definition))]
pub fn release_and_resize(
    w: &mut Draft<'_, Fleet, ReleaseAndResize>,
    occurrence: EntityRef<Occurrence>,
    released: bool,
    definition: EntityRef<Definition>,
    size: Option<u64>,
) -> Result<(), Error> {
    w.set(occurrence, Occurrence::RELEASED, released)?;
    w.set(definition, Definition::SIZE, size)
}

#[worth_query_host::action(name = "fleet.recipe_and_release", writes(Definition, Occurrence))]
pub fn recipe_and_release(
    w: &mut Draft<'_, Fleet, RecipeAndRelease>,
    definition: EntityRef<Definition>,
    recipe: u64,
    occurrence: EntityRef<Occurrence>,
    released: bool,
) -> Result<(), Error> {
    w.set(definition, Definition::RECIPE, recipe)?;
    w.set(occurrence, Occurrence::RELEASED, released)
}

#[worth_query_host::action(
    name = "fleet.seed_fan_out",
    writes(Definition, Occurrence, Instantiates)
)]
pub fn seed_fan_out(
    w: &mut Draft<'_, Fleet, SeedFanOut>,
    assembly: EntityRef<Assembly>,
    parts_count: u64,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Definition>, 65536>, Error> {
    let mut parts = Vec::new();
    for number in 1..parts_count {
        let part = w.in_scope(LIBRARY).insert(Definition {
            size: Some(2),
            recipe: 7,
        })?;
        insert_occurrence(w, assembly, number, part)?;
        parts.push(part);
    }
    insert_occurrence(w, assembly, parts_count, parts[parts.len() - 1])?;
    Ok(worth_query_decl::BoundedVec::new(parts)?)
}

#[worth_query_host::action(
    name = "fleet.seed_designers_world",
    writes(Definition, Occurrence, Instantiates)
)]
pub fn seed_designers_world(
    w: &mut Draft<'_, Fleet, SeedDesignersWorld>,
    assembly: EntityRef<Assembly>,
    recipe: u64,
) -> Result<
    (
        EntityRef<Definition>,
        EntityRef<Definition>,
        EntityRef<Occurrence>,
        EntityRef<Occurrence>,
    ),
    Error,
> {
    let bolt = w.in_scope(LIBRARY).insert(Definition {
        size: Some(2),
        recipe,
    })?;
    let plate = w.in_scope(LIBRARY).insert(Definition {
        size: Some(1),
        recipe,
    })?;
    let first = insert_occurrence(w, assembly, 1, bolt)?;
    let second = insert_occurrence(w, assembly, 2, plate)?;
    Ok((bolt, plate, first, second))
}

#[worth_query_host::action(
    name = "fleet.seed_librarian_occurrences",
    writes(Occurrence, Instantiates)
)]
pub fn seed_librarian_occurrences(
    w: &mut Draft<'_, Fleet, SeedLibrarianOccurrences>,
    assembly: EntityRef<Assembly>,
    part: EntityRef<Definition>,
    designs: u64,
    x: i64,
) -> Result<(), Error> {
    for number in 1..=designs {
        let occurrence = insert_occurrence(w, assembly, number, part)?;
        w.set(occurrence, Occurrence::X, x)?;
        w.set(occurrence, Occurrence::RELEASED, true)?;
    }
    Ok(())
}

#[worth_query_host::action(
    name = "fleet.seed_two_defs",
    writes(Definition, Occurrence, Instantiates)
)]
pub fn seed_two_defs(
    w: &mut Draft<'_, Fleet, SeedTwoDefs>,
    assembly: EntityRef<Assembly>,
) -> Result<
    (
        EntityRef<Definition>,
        EntityRef<Definition>,
        EntityRef<Occurrence>,
    ),
    Error,
> {
    let bolt = w.in_scope(LIBRARY).insert(Definition {
        size: Some(2),
        recipe: 7,
    })?;
    let plate = w.in_scope(LIBRARY).insert(Definition {
        size: None,
        recipe: 7,
    })?;
    let first = insert_occurrence(w, assembly, 1, bolt)?;
    insert_occurrence(w, assembly, 2, plate)?;
    Ok((bolt, plate, first))
}

#[worth_query_host::action(
    name = "fleet.seed_sheet_chain",
    writes(Sheet, Definition, Occurrence, Instantiates, Shows)
)]
pub fn seed_sheet_chain(
    w: &mut Draft<'_, Fleet, SeedSheetChain>,
    assembly: EntityRef<Assembly>,
) -> Result<(EntityRef<Definition>, EntityRef<Sheet>), Error> {
    let sheet = w.in_scope(SCOPE).insert(Sheet { ready: 1 })?;
    let bolt = w.in_scope(LIBRARY).insert(Definition {
        size: Some(2),
        recipe: 7,
    })?;
    let occurrence = insert_occurrence(w, assembly, 1, bolt)?;
    w.relate::<Shows>(sheet, occurrence)?;
    Ok((bolt, sheet))
}

#[worth_query_host::action(name = "fleet.redraw_sheet", writes(Sheet, Definition))]
pub fn redraw_sheet(
    w: &mut Draft<'_, Fleet, RedrawSheet>,
    sheet: EntityRef<Sheet>,
    ready: u64,
    definition: EntityRef<Definition>,
    size: u64,
) -> Result<(), Error> {
    w.set(sheet, Sheet::READY, ready)?;
    w.set(definition, Definition::SIZE, Some(size))
}

fn insert_occurrence<A>(
    w: &mut Draft<'_, Fleet, A>,
    assembly: EntityRef<Assembly>,
    number: u64,
    definition: EntityRef<Definition>,
) -> Result<EntityRef<Occurrence>, Error>
where
    A: worth_query_decl::lowering::Writes<Occurrence>
        + worth_query_decl::lowering::Writes<Instantiates>,
{
    let id = w.in_scope(SCOPE).insert(Occurrence {
        assembly,
        number,
        x: 100 * i64::try_from(number).unwrap(),
        released: false,
    })?;
    w.relate::<Instantiates>(id, definition)?;
    Ok(id)
}

const STATE: FollowPath<Occurrence, SolidState> =
    FollowPath::targets::<Instantiates>().then_sources::<StateOf>();

/// Main holds no released occurrence of a definition that is not ready, and
/// an undo returns it to no unready one, released or not.
pub struct ReleasedAreReady;

impl WorthGate for ReleasedAreReady {
    const NAME: &'static str = "fleet.released_are_ready";
    const REASONS: &'static [&'static str] = &["unready"];
    type Entity = Occurrence;
    const FOLLOWS: &'static [Follow<Occurrence>] = &[STATE.follow()];

    fn prepare_scope(_: &Landing) -> Scope<Occurrence> {
        Scope::changed()
    }

    fn check(
        landing: &Landing,
        _: &Scope<Occurrence>,
        rows: ScopeRows<'_, Occurrence>,
    ) -> Result<(), Violation> {
        for row in rows.iter().filter(|row| row.exists()) {
            if landing.movement != RefMove::Rewind && !row.get(Occurrence::RELEASED)? {
                continue;
            }
            let mut ready = false;
            for state in row.projected(STATE)?.iter() {
                ready |= state.get(SolidState::READY)?;
            }
            if !ready {
                return Err(Violation::with_subject("unready", row.id()));
            }
        }
        Ok(())
    }
}

const READY: BranchGateDecl = BranchGateDecl::of::<ReleasedAreReady>();

pub struct Governed;

impl ::worth_query_decl::__macro::WorthDeclaration for Governed {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Governed {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("fleet.governed", &[READY], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Governed)]
pub struct Main;

worth_program! {
    pub struct Fleet;
    name: "fleet",




    declare: [
        Governed, Main, Volumes, Readiness,
        Definition, SolidState, Assembly, Occurrence, Placed, Sheet, Stamp,
        Solve, Place, Draw,
        DefinePart, InsertAssembly, InstantiatePart, DefineAndInstantiate, ResizeDef, SetRecipe,
        SetReleased, RetargetOcc, UnrelateOcc, ReleaseAndResize, RecipeAndRelease, SeedFanOut,
        SeedDesignersWorld, SeedLibrarianOccurrences, SeedTwoDefs, SeedSheetChain, RedrawSheet,
        StateOf, Instantiates, PlacementOf, Shows
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn cube(x: f64, size: f64) -> SpatialBox<3> {
    SpatialBox::new([x, 0.0, 0.0], [x + size, size, size]).unwrap()
}

fn open(disk: &RamDisk) -> Home<Fleet> {
    worth_query_open::HomeBuilder::<Fleet>::new(RamMedia::new(disk), config())
        .bind_row_producer::<Solve>(|reads, id, rows| {
            let recipe = reads.read_field(id, Definition::RECIPE)?;
            let Some(size) = reads.read_field(id, Definition::SIZE)? else {
                return Ok(false);
            };
            if size == 0 {
                return Err(Unsolved::Empty.into());
            }
            let state = rows.put(
                Ordinal(0),
                NewSolidState {
                    bounds: cube(0.0, size as f64),
                    ready: size > 1,
                    derivation: recipe,
                },
            )?;
            rows.link::<StateOf>(state.into(), id.into())?;
            Ok(true)
        })
        .bind_row_producer::<Place>(|reads, id, rows| {
            let bounds =
                reads.linked_through::<Instantiates, StateOf, _, _>(id, SolidState::BOUNDS)?;
            let ready =
                reads.linked_through::<Instantiates, StateOf, _, _>(id, SolidState::READY)?;
            let Some((bounds, ready)) = bounds.zip(ready) else {
                return Ok(false);
            };
            let x = reads.read_field(id, Occurrence::X)? as f64;
            let placed = rows.put(
                Ordinal(0),
                NewPlaced {
                    number: reads.read_field(id, Occurrence::NUMBER)?,
                    ready: u64::from(ready),
                    bounds: cube(x, bounds.max()[0]),
                },
            )?;
            rows.link::<PlacementOf>(placed.into(), id.into())?;
            Ok(true)
        })
        .bind_row_producer::<Draw>(|reads, id, rows| {
            let ready = reads.linked_through::<Shows, PlacementOf, _, _>(id, Placed::READY)?;
            let stated = reads.read_field(id, Sheet::READY)?;
            if ready != Some(stated) {
                return Err(Undrawn::OutOfDate.into());
            }
            rows.put(Ordinal(0), NewStamp { ready: stated })?;
            Ok(stated == 1)
        })
        .open()
        .unwrap()
        .0
}

/// A session holding `abilities` on main and on each of `scopes`.
fn member(home: &Home<Fleet>, name: &str, scopes: &[ScopeKey]) -> Session<Fleet> {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    grant(home, (name, who), OWNER, GrantTarget::Branch(MAIN));
    for (at, scope) in scopes.iter().enumerate() {
        let label = format!("{name}/{at}");
        grant(home, (&label, who), OWNER, GrantTarget::Scope(*scope));
    }
    home.session(who).unwrap()
}

/// Edits both owners' rows.
fn engineer(home: &Home<Fleet>) -> Session<Fleet> {
    member(home, "engineer", &[SCOPE, LIBRARY])
}

fn act<A>(session: &Session<Fleet>, input: A) -> Result<A::Made, Error>
where
    Fleet: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: worth_query_host::InstalledAction<Fleet, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session.act(input).map_err(worth_query_host::Error::from)
}

fn assembly(session: &Session<Fleet>) -> EntityRef<Assembly> {
    act(session, InsertAssembly {}).unwrap()
}

fn resize(
    session: &Session<Fleet>,
    definition: EntityRef<Definition>,
    size: Option<u64>,
) -> Result<(), Error> {
    act(session, ResizeDef { definition, size })
}

fn numbers(rows: Vec<worth_query_host::DisclosedEntity<Placed>>) -> Vec<u64> {
    let number =
        |row: &worth_query_host::DisclosedEntity<Placed>| row.value(Placed::NUMBER).unwrap();
    let mut numbers: Vec<_> = rows.iter().map(|r| number(r).present().unwrap()).collect();
    numbers.sort_unstable();
    numbers
}

/// The occurrences whose placed volume meets the cube at `x` of `size`.
fn meeting(session: &Session<Fleet>, x: f64, size: f64) -> Vec<u64> {
    numbers(
        session
            .pin()
            .unwrap()
            .probe::<Volumes>(cube(x, size))
            .unwrap(),
    )
}

/// The occurrences placed as ready, or as not yet ready.
fn placed(session: &Session<Fleet>, ready: bool) -> Vec<u64> {
    let probe = worth_query_host::OrderedProbe::Exact(u64::from(ready));
    numbers(session.pin().unwrap().probe::<Readiness>(probe).unwrap())
}
