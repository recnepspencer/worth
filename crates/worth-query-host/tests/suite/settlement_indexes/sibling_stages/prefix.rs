use super::*;

#[derive(WorthProducer)]
#[worth(producer="schedule.prefix",evaluation=fresh,output=u64,reads(Inspection),required,
 rank=Inspection::POSITION,owner=Inspection::TRACK,stage=2)]
pub struct Prefix;
#[derive(WorthProducer)]
#[worth(producer="schedule.read_prefix",evaluation=fresh,output=u64,reads(Inspection),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=4)]
pub struct ReadPrefix;

worth_program! {
    pub struct Ordered;
    name:"ordered.schedule",
    entities:[Track,Booking,Inspection,Span],
    actions:[Edit],
    producers:[Split,Prefix,ReadPrefix],
    queries:[Checks],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn emitted_siblings_share_positions_but_equal_authored_root_ranks_are_rejected() {
    let home = Home::<Ordered>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Split, Booking>(split)
        .produce::<Prefix, Inspection>(|r, _| Ok(r.earlier::<Inspection>()?.len() as u64))
        .produce::<ReadPrefix, Inspection>(|r, id| {
            let value = r.produced::<Prefix, _>(id)?.unwrap();
            Ok(value + 10 * r.rank()?.unwrap())
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, first), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(Booking {
                start: 50,
                ..marker(track, 2, 0.1)
            })?;
            Ok((track, d.insert(marker(track, 1, 0.1))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let counts = || {
        let pin = s.pin().unwrap();
        pin.query(Checks)
            .unwrap()
            .rows()
            .iter()
            .map(|row| {
                pin.produced::<ReadPrefix, _>(row.id().unwrap())
                    .unwrap()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(counts(), [10, 10, 22, 22]);
    let before = s.pin().unwrap().commit();
    let tied = s.act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(marker(track, 1, 0.1)));
    assert!(matches!(
        tied,
        Err(Error::Invariant {
            rule: "distinct_subject_ranks",
            ..
        })
    ));
    assert_eq!(s.pin().unwrap().commit(), before);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(first, Booking::POSITION, 3)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(counts(), [32, 32, 20, 20]);
}

#[derive(WorthProducer)]
#[worth(producer="schedule.premature", evaluation=fresh, output=u64, reads(Inspection),required,
 rank=Booking::POSITION,owner=Booking::TRACK,stage=0)]
pub struct Premature;

worth_program! {
    pub struct Unordered;
    name:"premature.schedule",
    entities:[Track,Booking,Inspection,Span],
    actions:[Edit],
    producers:[Split,Premature],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_emitted_subject_cannot_declare_its_writers_stage() {
    let opened = Home::<Unordered>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Split, Booking>(split)
        .produce::<Premature, Inspection>(|_, _| Ok(0))
        .open();
    assert!(
        matches!(opened,Err(Error::Relational(inner)) if matches!(*inner,
        worth_relational::Error::Schema("expected a later stage of the emitting root")))
    );
}
