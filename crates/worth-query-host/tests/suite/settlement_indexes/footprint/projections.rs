use super::*;

#[derive(WorthSchema)]
#[worth(entity="formula.piece",disclosed_with=Track)]
pub struct Piece {
    pub track: EntityRef<Track>,
    pub start: i64,
    #[worth(derived = "start + 2")]
    pub end: i64,
}
#[derive(WorthManagedIndex)]
#[worth(index="formula.windows",on=Piece,ordered(end))]
pub struct Ends;
#[derive(WorthProducer)]
#[worth(producer="formula.place",evaluation=fresh,output=u64,reads(Booking),required,
 emits(Piece),rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Place;
worth_program! {
    pub struct Layout;
    name:"formula.layout",
    entities:[Booking,Track,Piece],
    indexes:[Ends],
    producers:[Place],
    actions:[Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
#[test]
fn an_emitted_rows_index_tracks_its_computed_upper_bound() {
    let home = Home::<Layout>::builder(
        RamMedia::new(&RamDisk::new()),
        config().workers(ExecutionRequestPolicy::Automatic(8.try_into().unwrap())),
    )
    .footprint(Booking::POSITION, |r| Footprint::Keys(vec![r]))
    .produce_rows::<Place, Booking>(|r, id, rows| {
        rows.put(
            b"piece",
            Piece {
                track: r.field(id, Booking::TRACK)?,
                start: r.field(id, Booking::START)?,
                end: 0,
            },
        )?;
        Ok(1)
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (_, receipt) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, 1, 3, 10, 0.1))?;
            d.insert(booking(track, 2, 8, 10, 0.5))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(receipt.derived().dag_nodes_executed, 2);
    assert_eq!(
        s.pin()
            .unwrap()
            .probe::<Ends>(&IndexProbe::succ([Value::Int(4)]))
            .unwrap()
            .len(),
        1
    );
}
