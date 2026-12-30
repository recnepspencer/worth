use super::*;
use crate::suite::fixture::entrant;

#[derive(worth_query_decl::WorthGroup)]
#[worth(group="timetable.totals.group",groups(Span by (Span::START)))]
pub struct Starts;

#[derive(worth_query_decl::WorthReduction)]
#[worth(reduction="timetable.totals", group=Starts,leaf(Span::END),summary=worth_query_decl::ExactSum<i64>)]
pub struct Totals;

#[derive(WorthProducer)]
#[worth(producer="timetable.history", evaluation=history_dependent, output=u64, reads(Booking::{AREA, END}))]
pub struct History;

#[derive(WorthProducer)]
#[worth(producer="timetable.count_earlier", subject = Booking, output=u64,
    rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK), probes_earlier(Windows))]
pub struct CountEarlier;

#[derive(WorthProducer)]
#[worth(producer="timetable.assign_count", subject = Booking, output=u64, emits(Span),
    rank=Booking::POSITION, owner=Booking::TRACK, uses(CountEarlier), reads(Booking::{AREA, END}))]
pub struct AssignCount;

worth_program! {
    pub struct Calendar;
    name:"timetable.calendar",
    entities:[Track,Booking,Span,Marker],
    reductions:[Totals],
    indexes:[Windows],
    actions:[Edit],
    producers:[CountEarlier,AssignCount,History],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Calendar>, Error> {
    Ok(Home::<Calendar>::builder(RamMedia::new(disk), config())
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<CountEarlier>(|_, _| Ok(0))
        .produce_rows::<AssignCount>(|r, id, rows| {
            let end = r.field(id, Booking::END)?;
            rows.put(
                Ordinal(0),
                NewSpan {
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
    let pair = |result: worth_query_decl::Reduced<worth_query_decl::ExactSum<i64>>| {
        let worth_query_decl::Reduced::Complete(s) = result else {
            panic!("missing span")
        };
        s.total().unwrap()
    };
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
        let total = s.pin()?.reduced::<Totals>(&Starts::of(track, (1,)))?;
        assert_eq!(pair(total), (n, 4 + 5 * i128::from(n - 1)));
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(first, Booking::END, 9))?
            .executed()?;
        let total = s.pin()?.reduced::<Totals>(&Starts::of(track, (1,)))?;
        assert_eq!(pair(total), (n, 9 + 5 * i128::from(n - 1)));
        home.checkpoint()?;
        drop(s);
        drop(home);
        let home = open(&disk)?;
        let s = home.session(who)?;
        let recovered = s.pin()?.reduced::<Totals>(&Starts::of(track, (1,)))?;
        assert_eq!(pair(recovered), pair(total));
        let hidden = home
            .session(outsider)?
            .pin()?
            .reduced::<Totals>(&Starts::of(track, (1,)));
        s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(first))?
            .executed()?;
        let remaining = s.pin()?.reduced::<Totals>(&Starts::of(track, (1,)))?;
        assert_eq!(pair(remaining), (n - 1, 5 * i128::from(n - 1)));
        drop(s);
        drop(home);
        let home = open(&disk)?;
        let after = home
            .session(who)?
            .pin()?
            .reduced::<Totals>(&Starts::of(track, (1,)))?;
        assert_eq!(pair(after), pair(remaining));
        assert_eq!(hidden?, worth_query_decl::Reduced::Undisclosed);
        Ok(())
    };
    world(1)?;
    world(3)?;
    Ok(())
}

#[test]
fn count_only_earlier_probe_does_not_cycle_with_its_downstream_writer() {
    let home = Home::<Calendar>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |rank| {
            worth_query_decl::Footprint::Keys(vec![rank])
        })
        .produce::<CountEarlier>(|r, id| {
            let track = r.field(id, Booking::TRACK)?;
            Ok(r.earlier()
                .probe::<Windows>(track, &IndexProbe::Stab(Value::Int(5)))?
                .len() as u64)
        })
        .produce_rows::<AssignCount>(|r, id, rows| {
            let count = r.output::<CountEarlier>(id)?.unwrap();
            rows.put(
                Ordinal(0),
                NewSpan {
                    start: 1,
                    end: 10,
                    label: count,
                    area: area(0.1),
                },
            )?;
            Ok(count)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "planner", EDITOR);
    let s = home.session(who).unwrap();
    let ((first, second), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |w| {
            let track = w.insert(Track {
                calendar: 1,
                support: 2,
            })?;
            let first = w.insert(booking(track, 1, 1, 10, 0.1))?;
            let second = w.insert(booking(track, 2, 1, 10, 0.1))?;
            Ok((first, second))
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.produced::<AssignCount>(first).unwrap(), Some(0));
    assert_eq!(pin.produced::<AssignCount>(second).unwrap(), Some(1));
}
