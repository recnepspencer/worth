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



    declare: [Windows, Track,Booking,Span, Available,Warning,Labels, Edit],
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
                for span in r.probe::<Windows>(id, 2)? {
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
        let (out, _) = home
            .session(who)?
            .act(Run::fresh(Edit::ops(vec![
                TimetableOp::InsertTrack {
                    scope: None,
                    calendar: 40,
                    support: 1,
                },
                booking_on_op(0, 1, 1, 1, 0.1),
            ])))?
            .executed()?;
        let subject = (out.tracks[0], out.bookings[0]);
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
            let op = match step {
                0 => TimetableOp::SetBookingPosition {
                    booking: id,
                    position: 2,
                },
                1 => TimetableOp::SetBookingPosition {
                    booking: id,
                    position: 3,
                },
                2 => TimetableOp::SetBookingMarker {
                    booking: id,
                    marker: true,
                },
                3 => TimetableOp::SetBookingStart {
                    booking: id,
                    start: 0,
                },
                4 => TimetableOp::SetBookingEnd {
                    booking: id,
                    end: 2,
                },
                _ => TimetableOp::SetBookingEnd {
                    booking: id,
                    end: 0,
                },
            };
            s.act(Run::fresh(Edit::one(op)))?.executed()?;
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
            assert_eq!(s.pin()?.probe::<Windows>(2)?.len(), labels.len());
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
    let mut ops = Vec::with_capacity(inputs.len() * 2);
    for (index, input) in inputs.iter().enumerate() {
        ops.push(TimetableOp::InsertTrack {
            scope: None,
            calendar: 2,
            support: index as u64,
        });
        ops.push(TimetableOp::InsertBookingOnTrack {
            track_idx: index as u64,
            scope: None,
            position: input.label,
            start: input.start,
            end: input.end,
            area: area(0.1),
            marker: input.marker,
        });
    }
    let (out, _) = session.act(Run::fresh(Edit::ops(ops)))?.executed()?;
    let subjects = out.tracks.into_iter().zip(out.bookings).collect();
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
            let mut ops = Vec::with_capacity(inputs.len());
            for (input, &(_, id)) in inputs.iter_mut().zip(&subjects) {
                match input.draw() % 4 {
                    0 => {
                        input.label = input.draw();
                        ops.push(TimetableOp::SetBookingPosition {
                            booking: id,
                            position: input.label,
                        });
                    }
                    1 => {
                        input.marker = !input.marker;
                        ops.push(TimetableOp::SetBookingMarker {
                            booking: id,
                            marker: input.marker,
                        });
                    }
                    2 => {
                        input.start = 1 - input.start;
                        ops.push(TimetableOp::SetBookingStart {
                            booking: id,
                            start: input.start,
                        });
                    }
                    _ => {
                        input.end = 1 - input.end;
                        ops.push(TimetableOp::SetBookingEnd {
                            booking: id,
                            end: input.end,
                        });
                    }
                }
            }
            live.act(Run::fresh(Edit::ops(ops)))?.executed()?;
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
