//! Only the booking has producers. Its linked span has no index of its own.
use super::*;

#[derive(WorthSchema)]
#[worth(relation="timetable.has_span",from=Booking,to=Span)]
pub struct HasSpan;

#[derive(WorthProducer)]
#[worth(producer="timetable.split",evaluation=fresh,output=u64,reads(Booking),required,
 emits(Span,HasSpan),rank=Booking::POSITION,owner=Booking::TRACK,stage=0)]
pub struct Split;

worth_program! {
    pub struct Linked;
    name:"timetable.linked",
    entities:[Track,Booking,Span],
    relations:[HasSpan],
    actions:[Edit],
    producers:[Split,Check],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn unindexed_spans_follow_downward_reorders_and_value_edits() {
    let home = Home::<Linked>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Split, Booking>(|r, id, rows| {
            let start = r.field(id, Booking::START)?;
            let label = start as u64;
            let span = rows.put(
                b"span",
                Span {
                    track: r.field(id, Booking::TRACK)?,
                    start,
                    end: r.field(id, Booking::END)?,
                    label,
                    area: r.field(id, Booking::AREA)?,
                },
            )?;
            rows.link::<HasSpan>(id.into(), span.into())?;
            Ok(label)
        })
        .produce::<Check, Booking>(|r, id| {
            let mut total = 0;
            for span in r.neighbors::<HasSpan>(id)? {
                total += r.field(span, Span::LABEL)?;
            }
            Ok(total)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (id, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(track, 5, 7, 12, 0.1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let checked = || s.pin().unwrap().produced::<Check, _>(id).unwrap();
    assert_eq!(checked(), Some(7));
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(id, Booking::POSITION, 1))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(checked(), Some(7));
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(id, Booking::START, 9))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(checked(), Some(9));
}
