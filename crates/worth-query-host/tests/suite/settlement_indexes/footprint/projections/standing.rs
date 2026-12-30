//! Emission gives the row a rank. Its name standing is computed separately.
use super::*;
use crate::suite::fixture::{
    datums::{Face, Faces, Model, Release},
    OWNER,
};
use worth_query_decl::{NameStanding, NamedRef};

#[derive(WorthSchema)]
#[worth(entity="drawing.request", disclosed_with=Model)]
pub struct Request {
    pub model: EntityRef<Model>,
    pub position: u64,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(WorthSchema)]
#[worth(entity="drawing.pick", disclosed_with=Model, via=model, local_key=Ordinal)]
pub struct Pick {
    pub model: EntityRef<Model>,
    pub position: u64,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(WorthAction)]
#[worth(action = "drawing.plan", writes(Model, Face, Request))]
pub struct Plan {}

#[derive(WorthProducer)]
#[worth(producer="drawing.pick_face", subject=Request, emits(Pick),
    rank=Request::POSITION, owner=Request::MODEL, reads(Request::{POSITION,TARGET}))]
pub struct PickFace;

#[derive(WorthProducer)]
#[worth(producer="drawing.prior", subject=Pick, output=Vec<u64>,
    rank=Request::POSITION, owner=Request::MODEL, reads_earlier(Pick::STATE))]
pub struct Prior;

#[derive(WorthQuery)]
#[worth(query="drawing.picks", from=Pick, public, order_by(position))]
pub struct Picks;

worth_program! {
    pub struct Drawing;
    name:"drawing",
    entities:[Model, Face, Request, Pick],
    naming:[Faces],
    policies:[Release],
    producers:[PickFace, Prior],
    actions:[Plan],
    queries:[Picks],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn earlier_emitted_standings_follow_the_named_faces_retirement() -> Result<(), Error> {
    let home = Home::<Drawing>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Request::POSITION, |rank| Footprint::Keys(vec![rank]))
        .produce_rows::<PickFace, Request>(|r, id, rows| {
            rows.put(
                Ordinal(0),
                NewPick {
                    position: r.field(id, Request::POSITION)?,
                    target: r.field(id, Request::TARGET)?,
                },
            )?;
            Ok(())
        })
        .produce::<Prior, Pick>(|r, _| {
            let mut live = 0;
            let mut retired = 0;
            for pick in r.earlier::<Pick>()? {
                match r.field(pick, Pick::STATE)? {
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
    let (first, _) = s
        .act::<Plan, _>(Run::Fresh, who, None, |d| {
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
        })?
        .executed()?;
    let counts = || {
        let pin = s.pin().unwrap();
        pin.query(Picks)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                pin.produced::<Prior, _>(row.id().unwrap())
                    .unwrap()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(counts(), [vec![0, 0], vec![1, 0], vec![2, 0]]);
    s.act::<Plan, _>(Run::Fresh, who, None, |d| d.delete(first))?
        .executed()?;
    assert_eq!(counts(), [vec![0, 0], vec![0, 1], vec![1, 1]]);
    Ok(())
}
