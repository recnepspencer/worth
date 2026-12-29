use super::*;
use crate::suite::fixture::entrant;

#[derive(WorthManagedIndex)]
#[worth(index="timetable.totals",on=Span,group_sum(track,start,end),unit="minutes")]
pub struct Totals;

#[derive(WorthProducer)]
#[worth(producer="timetable.history",evaluation=history_dependent,output=u64,reads(Booking))]
pub struct History;

worth_program! {
    pub struct Calendar;
    name:"timetable.calendar",
    entities:[Track,Booking,Span,Marker],
    indexes:[Totals],
    actions:[Edit],
    producers:[Early,Assign,History],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Calendar>, Error> {
    Ok(Home::<Calendar>::builder(RamMedia::new(disk), config())
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<Early, Booking>(|_, _| Ok(0))
        .produce_rows::<Assign, Booking>(|r, id, rows| {
            let end = r.field(id, Booking::END)?;
            rows.put(
                b"span",
                Span {
                    track: r.field(id, Booking::TRACK)?,
                    start: 1,
                    end,
                    label: 1,
                    area: r.field(id, Booking::AREA)?,
                },
            )?;
            Ok(1)
        })
        .open()?
        .0)
}

#[test]
fn reading_stats_reject_history_dependent_producers() -> Result<(), Error> {
    let home = open(&RamDisk::new())?;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who)?;
    assert!(matches!(
        home.reading_stats::<History>(&s.pin()?, None),
        Err(Error::Unsupported { .. })
    ));
    Ok(())
}

#[test]
fn emitted_totals_follow_replacements_and_hide_other_classes() -> Result<(), Error> {
    let world = |n: u64| -> Result<_, Error> {
        let disk = RamDisk::new();
        let home = open(&disk)?;
        let who = principal(&home, "editor", EDITOR);
        let s = home.session(who)?;
        let outsider = entrant(&home, "other");
        let ((track, first), _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let track = d.insert(Track {
                    calendar: 1,
                    support: 1,
                })?;
                let first = d.insert(booking(track, 1, 1, 4, 1.0))?;
                for i in 2..=n {
                    d.insert(booking(track, i, 1, 5, i as f64))?;
                }
                Ok((track, first))
            })?
            .executed()?;
        let total = s.pin()?.group_total::<Totals>(track, 1)?;
        assert_eq!((total.count(), total.sum()), (n, 4 + 5 * i128::from(n - 1)));
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(first, Booking::END, 9))?
            .executed()?;
        let total = s.pin()?.group_total::<Totals>(track, 1)?;
        assert_eq!((total.count(), total.sum()), (n, 9 + 5 * i128::from(n - 1)));
        home.checkpoint()?;
        drop(s);
        drop(home);
        let home = open(&disk)?;
        let s = home.session(who)?;
        let recovered = s.pin()?.group_total::<Totals>(track, 1)?;
        assert_eq!(
            (recovered.count(), recovered.sum()),
            (total.count(), total.sum())
        );
        let hidden = home
            .session(outsider)?
            .pin()?
            .group_total::<Totals>(track, 1);
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(first))?
            .executed()?;
        let remaining = s.pin()?.group_total::<Totals>(track, 1)?;
        assert_eq!(
            (remaining.count(), remaining.sum()),
            (n - 1, 5 * i128::from(n - 1))
        );
        drop(s);
        drop(home);
        let home = open(&disk)?;
        let after = home.session(who)?.pin()?.group_total::<Totals>(track, 1)?;
        assert_eq!(
            (after.count(), after.sum()),
            (remaining.count(), remaining.sum())
        );
        assert!(hidden.is_err());
        Ok(hidden
            .map(|t| (t.count(), t.sum()))
            .map_err(|e| format!("{e:?}")))
    };
    assert_eq!(world(1)?, world(3)?);
    Ok(())
}
