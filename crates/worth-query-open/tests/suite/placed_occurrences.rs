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
    Scope, ScopeKey, ScopeRows, SpatialBox, Violation, WorthAction, WorthBranch, WorthEntity,
    WorthIndex, WorthProducer,
};
use worth_query_host::{Acted, Error, GrantTarget, Home, Run, Session, SnapshotRead, MAIN};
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

#[derive(WorthAction)]
#[worth(
    name = "fleet.edit",
    writes(Definition, Assembly, Occurrence, Instantiates, Sheet, Shows)
)]
pub struct Edit {}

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




    declare: [Governed, Main, Volumes, Readiness, Definition, SolidState, Assembly, Occurrence, Placed, Sheet, Stamp, Solve, Place, Draw, Edit, StateOf, Instantiates, PlacementOf, Shows],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

type Writer<'a> = worth_query_host::Draft<'a, Fleet, Edit>;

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

fn edit<R>(
    session: &Session<Fleet>,
    mut write: impl FnMut(&mut Writer<'_>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act(Run::fresh(session.principal(), Edit {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

fn define(w: &mut Writer<'_>, size: Option<u64>) -> Result<EntityRef<Definition>, Error> {
    w.in_scope(LIBRARY).insert(Definition { size, recipe: 7 })
}

fn assembly(session: &Session<Fleet>) -> EntityRef<Assembly> {
    edit(session, |w| {
        w.in_scope(SCOPE).insert(Assembly { number: 1 })
    })
    .unwrap()
}

/// Occurrence `number` of `definition`, at `x = 100 * number`.
fn instantiate(
    w: &mut Writer<'_>,
    assembly: EntityRef<Assembly>,
    number: u64,
    definition: EntityRef<Definition>,
) -> Result<EntityRef<Occurrence>, Error> {
    let id = w.in_scope(SCOPE).insert(Occurrence {
        assembly,
        number,
        x: 100 * i64::try_from(number).unwrap(),
        released: false,
    })?;
    w.relate::<Instantiates>(id, definition)?;
    Ok(id)
}

fn resize(
    session: &Session<Fleet>,
    definition: EntityRef<Definition>,
    size: Option<u64>,
) -> Result<(), Error> {
    edit(session, |w| w.set(definition, Definition::SIZE, size))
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
    let probe = worth_query_ops::OrderedProbe::Exact(u64::from(ready));
    numbers(session.pin().unwrap().probe::<Readiness>(probe).unwrap())
}
