//! The condition and its emitted spans are two observations of one evaluation.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthProducer)]
#[worth(name="calendar.available", subject = Booking, output=bool, emits(Span), reads(Booking::{END, MARKER, POSITION, START, TRACK}, Track::CALENDAR))]
pub struct Available;

#[derive(WorthProducer)]
#[worth(name="calendar.warning", subject = Booking, output=bool, reads(Booking::{END, MARKER, POSITION, START, TRACK}), uses(Available))]
pub struct Warning;

#[derive(WorthProducer)]
#[worth(name="calendar.labels", subject = Track, output=Vec<u64>, reads(Span::LABEL), probes(Windows))]
pub struct Labels;

worth_program! {
    pub struct Calendar;
    name:"calendar.cutoff",
    entities:[Track,Booking,Span],
    indexes:[Windows],
    actions:[Edit],
    producers:[Available,Warning,Labels],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Result<Home<Calendar>, Error> {
    Ok(
        worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(disk), config())
            .bind_row_producer::<Available>(|r, id, rows| {
                let active = if r.read_field(id, Booking::MARKER)? {
                    r.read_field(id, Booking::END)?
                } else {
                    r.read_field(id, Booking::START)?
                } > 0;
                if active {
                    let track = r.read_field(id, Booking::TRACK)?;
                    let label = r.read_field(id, Booking::POSITION)?;
                    for i in 0..r.read_field(track, Track::CALENDAR)? {
                        rows.put(
                            Ordinal(i64::try_from(i).unwrap()),
                            NewSpan {
                                start: 1,
                                end: 3,
                                // The first edit changes 39 spans, the second all 40.
                                label: if i == 0 { label / 3 } else { label },
                                area: area(0.1),
                            },
                        )?;
                    }
                }
                Ok(active)
            })
            .bind_producer::<Warning>(|r, id| Ok(!r.output::<Available>(id)?.unwrap_or_default()))
            .bind_producer::<Labels>(|r, id| {
                let mut labels = Vec::new();
                for span in r.probe::<Windows>(id, &IndexProbe::Stab(Value::Int(2)))? {
                    labels.push(r.read_field(span, Span::LABEL)?);
                }
                labels.sort_unstable();
                Ok(labels)
            })
            .open()?
            .0,
    )
}

type Subject = (EntityRef<Track>, EntityRef<Booking>);

fn snapshot(s: &Session<Calendar>, (track, id): Subject) -> Result<(bool, bool, Vec<u64>), Error> {
    let pin = s.pin()?;
    Ok((
        pin.output::<Available>(id)?.unwrap(),
        pin.output::<Warning>(id)?.unwrap(),
        pin.output::<Labels>(track)?.unwrap(),
    ))
}

#[test]
fn an_unchanged_condition_wakes_nobody() -> Result<(), Error> {
    for reopen in [false, true] {
        let disk = RamDisk::new();
        let mut home = open(&disk)?;
        let who = principal(&home, "editor", EDITOR);
        let (subject, _) = home
            .session(who)?
            .act(Run::fresh(who, Edit {}), |d, _| {
                let track = d.insert(Track {
                    calendar: 40,
                    support: 1,
                })?;
                Ok((track, d.insert(booking(track, 1, 1, 1, 0.1))?))
            })?
            .executed()?;
        let id = subject.1;
        let mut labels = vec![1; 40];
        labels[0] = 0;
        for step in 0..6 {
            if reopen {
                worth_query_ops::OpsHome::new(&home).checkpoint()?;
                drop(home);
                home = open(&disk)?;
            }
            let s = home.session(who)?;
            assert_eq!(snapshot(&s, subject)?, (true, false, labels.clone()));
            let stats = worth_query_ops::OpsHome::new(&home).diagnostics();
            let runs = || {
                stats
                    .settlement_stats::<Warning>(Some(id.id()))
                    .unwrap()
                    .settlement
                    .executions
            };
            let writers = || {
                stats
                    .settlement_stats::<Available>(Some(id.id()))
                    .unwrap()
                    .settlement
                    .executions
            };
            let before = (writers(), runs());
            s.act(Run::fresh(who, Edit {}), |d, _| match step {
                0 => d.set(id, Booking::POSITION, 2),
                1 => d.set(id, Booking::POSITION, 3),
                2 => d.set(id, Booking::MARKER, true),
                3 => d.set(id, Booking::START, 0),
                4 => d.set(id, Booking::END, 2),
                _ => d.set(id, Booking::END, 0),
            })?
            .executed()?;
            if step == 0 {
                labels[1..].fill(2);
            }
            if step == 1 {
                labels.fill(3);
                labels[0] = 1;
            }
            if step == 5 {
                labels.clear();
            }
            assert_eq!(
                snapshot(&s, subject)?,
                (step != 5, step == 5, labels.clone())
            );
            assert_eq!(
                s.pin()?
                    .probe::<Windows>(&IndexProbe::Stab(Value::Int(2)))?
                    .len(),
                labels.len()
            );
            assert_eq!(
                (writers() - before.0, runs() - before.1),
                (u64::from(step != 3), u64::from(step == 5)),
                "step {step}, reopen {reopen}"
            );
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Inputs {
    seed: u64,
    label: u64,
    start: i64,
    end: i64,
    marker: bool,
}

impl Inputs {
    fn draw(&mut self) -> u64 {
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.seed >> 32
    }
}

fn scratch(inputs: &[Inputs]) -> Result<(Session<Calendar>, Vec<Subject>), Error> {
    let home = open(&RamDisk::new())?;
    let who = principal(&home, "editor", EDITOR);
    let session = home.session(who)?;
    let (subjects, _) = session
        .act(Run::fresh(who, Edit {}), |d, _| {
            let mut subjects = Vec::new();
            for (index, input) in inputs.iter().enumerate() {
                let track = d.insert(Track {
                    calendar: 2,
                    support: index as u64,
                })?;
                let mut row = booking(track, input.label, input.start, input.end, 0.1);
                row.marker = input.marker;
                subjects.push((track, d.insert(row)?));
            }
            Ok(subjects)
        })?
        .executed()?;
    Ok((session, subjects))
}

// Each batch has independent owners and its own Homes. Let the test runner
// schedule the four batches separately so each has its own timeout.
mod two_thousand_seeded_edit_sequences_match_fresh_homes {
    use super::*;

    fn compare(seeds: std::ops::Range<u64>) -> Result<(), Error> {
        let mut inputs = seeds
            .clone()
            .map(|seed| Inputs {
                seed,
                label: seed + 1,
                start: 1,
                end: i64::from(seed % 2 == 0),
                marker: false,
            })
            .collect::<Vec<_>>();
        let (live, subjects) = scratch(&inputs)?;
        for step in 0..4 {
            live.act(Run::fresh(live.principal(), Edit {}), |d, _| {
                for (input, &(_, id)) in inputs.iter_mut().zip(&subjects) {
                    match input.draw() % 4 {
                        0 => {
                            input.label = input.draw();
                            d.set(id, Booking::POSITION, input.label)?;
                        }
                        1 => {
                            input.marker = !input.marker;
                            d.set(id, Booking::MARKER, input.marker)?;
                        }
                        2 => {
                            input.start = 1 - input.start;
                            d.set(id, Booking::START, input.start)?;
                        }
                        _ => {
                            input.end = 1 - input.end;
                            d.set(id, Booking::END, input.end)?;
                        }
                    }
                }
                Ok(())
            })?
            .executed()?;
            let (fresh, copies) = scratch(&inputs)?;
            for (seed, (&id, copy)) in seeds.clone().zip(subjects.iter().zip(copies)) {
                assert_eq!(
                    snapshot(&live, id)?,
                    snapshot(&fresh, copy)?,
                    "seed {seed}, step {step}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn first_batch_of_seeded_edits_matches_fresh_homes() -> Result<(), Error> {
        compare(0..500)
    }

    #[test]
    fn second_batch_of_seeded_edits_matches_fresh_homes() -> Result<(), Error> {
        compare(500..1000)
    }

    #[test]
    fn third_batch_of_seeded_edits_matches_fresh_homes() -> Result<(), Error> {
        compare(1000..1500)
    }

    #[test]
    fn fourth_batch_of_seeded_edits_matches_fresh_homes() -> Result<(), Error> {
        compare(1500..2000)
    }
}
