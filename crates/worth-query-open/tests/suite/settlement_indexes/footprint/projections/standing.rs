//! Emission gives the row a rank. Its name standing is computed separately.
use super::*;
use crate::suite::fixture::{
    datums::{Face, Faces, Model, Release},
    OWNER,
};
use worth_query_decl::{NameStanding, NamedRef};
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(WorthEntity)]
#[worth(name="drawing.request", disclosed_with=Model)]
pub struct Request {
    pub model: EntityRef<Model>,
    pub position: u64,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(WorthEntity)]
#[worth(name="drawing.pick", disclosed_with=Model, via=model, local_key=Ordinal)]
pub struct Pick {
    pub model: EntityRef<Model>,
    pub position: u64,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[worth_query_host::action(name = "drawing.plan", writes(Model, Face, Request))]
pub fn plan(d: &mut worth_query_host::Draft<'_, Drawing, Plan>) -> Result<EntityRef<Face>, Error> {
    let model = d.insert(Model { revision: 1 })?;
    let first = d.insert(Face { model, area: 10 })?;
    let second = d.insert(Face { model, area: 20 })?;
    d.name_entity(first, "pick.faces", b"first")?;
    d.name_entity(second, "pick.faces", b"second")?;
    for (position, face) in [(2, second), (1, first), (3, second)] {
        let target = d.named::<Faces>(face)?;
        d.insert(
            NewRequest {
                model,
                position,
                target,
            }
            .build()?,
        )?;
    }
    Ok(first)
}

#[derive(WorthProducer)]
#[worth(name="drawing.pick_face", subject=Request, emits(Pick),
    rank=Request::POSITION, owner=Request::MODEL, reads(Request::{POSITION,TARGET}))]
pub struct PickFace;

#[derive(WorthProducer)]
#[worth(name="drawing.prior", subject=Pick, output=Vec<u64>,
    rank=Request::POSITION, owner=Request::MODEL, reads_earlier(Pick::STATE))]
pub struct Prior;

#[derive(WorthQuery)]
#[worth(name="drawing.picks", from=Pick, public, order_by(position))]
pub struct Picks;

#[worth_query_host::action(name = "drawing.delete_face", writes(Face))]
pub fn delete_face(
    d: &mut worth_query_host::Draft<'_, Drawing, DeleteFace>,
    row: worth_query_decl::EntityRef<Face>,
) -> Result<(), worth_query_host::Error> {
    d.delete(row)
}

worth_program! {
    pub struct Drawing;
    name:"drawing",


    declare: [Release, Model, Face, Request, Pick, PickFace, Prior, Plan, Faces, Picks, DeleteFace],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn earlier_emitted_standings_follow_the_named_faces_retirement() -> Result<(), Error> {
    let home =
        worth_query_open::HomeBuilder::<Drawing>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Request::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
            .bind_row_producer::<PickFace>(|r, id, rows| {
                rows.put(
                    Ordinal(0),
                    NewPick {
                        position: r.read_field(id, Request::POSITION)?,
                        target: r.read_field(id, Request::TARGET)?,
                    },
                )?;
                Ok(())
            })
            .bind_producer::<Prior>(|r, _| {
                let mut live = 0;
                let mut retired = 0;
                for pick in r.earlier().subjects()? {
                    match r.earlier().read_field(pick, Pick::STATE)? {
                        NameStanding::Live => live += 1,
                        NameStanding::Retired => retired += 1,
                        NameStanding::Choose | NameStanding::Unresolved => {}
                    }
                }
                Ok(vec![live, retired])
            })
            .open()?
            .0;
    let who = principal(&home, "designer", OWNER);
    let s = home.session(who)?;
    let (first, _) = s.act(Run::fresh(Plan {}))?.executed()?;
    let counts = || {
        let pin = s.pin().unwrap();
        pin.query(Picks)
            .unwrap()
            .rows()
            .iter()
            .map(|row| pin.output::<Prior>(row.id().unwrap()).unwrap().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(counts(), [vec![0, 0], vec![1, 0], vec![2, 0]]);
    s.act(Run::fresh(DeleteFace { row: first }))?.executed()?;
    assert_eq!(counts(), [vec![0, 0], vec![0, 1], vec![1, 1]]);
    Ok(())
}
