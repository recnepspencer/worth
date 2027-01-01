//! A committed box runs the producers whose region it left or entered, and
//! nothing else: not their neighbours, not a reader of an equal answer, and
//! not a producer a dropped preview or a restart had touched.
use super::super::fixture::{grant, EDITED_ELSEWHERE};
use super::*;
use crate::suite::one_job::{runs, SaveOnce};
use worth_query_decl::Ability;
use worth_query_host::{GrantTarget, SnapshotRead};

use worth_query_ops::ProducerStats;

#[derive(WorthEntity)]
#[worth(name = "yard.site")]
pub struct Site {
    name: u64,
}

#[derive(WorthEntity)]
#[worth(name = "yard.crate", disclosed_with = Site)]
pub struct Crate {
    site: EntityRef<Site>,
    floor: u64,
    area: SpatialBox<3>,
}

/// Counts the crates that meet the ten metres after `start`.
#[derive(WorthEntity)]
#[worth(name = "yard.window", disclosed_with = Site)]
pub struct Window {
    start: u64,
    site: EntityRef<Site>,
}

#[derive(WorthIndex)]
#[worth(name = "yard.crates", on = Crate, spatial(floor; area))]
pub struct Crates;

#[derive(WorthProducer)]
#[worth(name = "yard.held", subject = Window, output = u64, reads(Window::{SITE, START}, Crate::SITE), probes(Crates))]
pub struct Held;

/// Reads only the count.
#[derive(WorthProducer)]
#[worth(name = "yard.sign", subject = Window, output = u64, reads(Window::START), uses(Held))]
pub struct Sign;

/// The crates that meet this height on the first floor.
#[derive(WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "yard.height")]
pub struct Height(u64);

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "yard.report", question = Height, probes(Crates), output = u64, reads(Crate::SITE), memo = none)]
pub struct Survey;

#[derive(Clone, Default)]
pub struct YardHooks {
    pub on_probe: Arc<Mutex<Option<Box<dyn FnMut(usize) -> Result<(), Error> + Send>>>>,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "yard.op")]
#[repr(u8)]
pub enum YardOp {
    Furnish {
        windows: u64,
        low: worth_query_decl::CanonicalF64,
    } = 1,
    SetCrateArea {
        item: EntityRef<Crate>,
        area: SpatialBox<3>,
    } = 2,
    InsertCrate {
        site: EntityRef<Site>,
        floor: u64,
        area: SpatialBox<3>,
    } = 3,
    SetWindowStart {
        window: EntityRef<Window>,
        start: u64,
    } = 4,
    InsertScopedSiteAndCrate {
        scope: u64,
        name: u64,
        low: worth_query_decl::CanonicalF64,
    } = 5,
    ProbeCratesAndHook = 6,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.yard_out",version=1,life=owner)]
pub struct YardOut {
    pub sites: worth_query_decl::BoundedVec<EntityRef<Site>, 4096>,
    pub crates: worth_query_decl::BoundedVec<EntityRef<Crate>, 4096>,
    pub windows: worth_query_decl::BoundedVec<EntityRef<Window>, 4096>,
}

pub type Move = MoveAction;
#[worth_query_host::action(
    name = "yard.move",
    writes(Site, Crate, Window),
    probes(Crates),
    with = YardHooks
)]
pub fn move_action(
    d: &mut Draft<'_, Yard, Move>,
    hooks: &YardHooks,
    ops: worth_query_decl::BoundedVec<YardOp, 4096>,
) -> Result<YardOut, Error> {
    let mut out = YardOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            YardOp::Furnish { windows, low } => {
                let site = d.insert(Site { name: 1 })?;
                let area = crate_at(low.to_f64());
                let moved = d.insert(Crate {
                    site,
                    floor: 1,
                    area,
                })?;
                out.sites.try_push(site)?;
                out.crates.try_push(moved)?;
                for n in 0..windows {
                    out.windows.try_push(d.insert(Window {
                        start: n * 10,
                        site,
                    })?)?;
                }
            }
            YardOp::SetCrateArea { item, area } => {
                d.set(item, Crate::AREA, area)?;
            }
            YardOp::InsertCrate { site, floor, area } => {
                out.crates
                    .try_push(d.insert(Crate { site, floor, area })?)?;
            }
            YardOp::SetWindowStart { window, start } => {
                d.set(window, Window::START, start)?;
            }
            YardOp::InsertScopedSiteAndCrate { scope, name, low } => {
                let site = d
                    .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(scope))
                    .insert(Site { name })?;
                let area = crate_at(low.to_f64());
                out.sites.try_push(site)?;
                out.crates.try_push(d.insert(Crate {
                    site,
                    floor: 1,
                    area,
                })?)?;
            }
            YardOp::ProbeCratesAndHook => {
                let query = (1_u64, crate_at(0.));
                let mut found = 0;
                d.edit_ordered(
                    &[()],
                    |v, ()| Ok::<_, Error>(v.probe::<Crates>(query)?.len()),
                    |_, count| {
                        found = count;
                        Ok(())
                    },
                )?;
                if let Some(ref mut f) = *hooks.on_probe.lock().unwrap() {
                    f(found)?;
                }
                d.insert(Site { name: 3 })?;
            }
        }
    }
    Ok(out)
}

worth_program! {
    pub struct Yard;
    name: "yard",
    resources: [YardHooks],
    declare: [Crates, Site, Crate, Window, Held, Sign, Move, Survey],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The windows counted and the signs painted, in order.
type Ran = Arc<Mutex<(Vec<u64>, Vec<u64>)>>;

fn yard(disk: &RamDisk, ran: &Ran) -> Home<Yard> {
    yard_with_hooks(disk, ran, YardHooks::default())
}

fn yard_with_hooks(disk: &RamDisk, ran: &Ran, hooks: YardHooks) -> Home<Yard> {
    let (counted, painted) = (ran.clone(), ran.clone());
    worth_query_open::HomeBuilder::<Yard>::new(RamMedia::new(disk), config())
        .provide(hooks)
        .bind_producer::<Held>(move |r, id| {
            let start = r.read_field(id, Window::START)?;
            counted.lock().unwrap().0.push(start);
            let site = r.read_field(id, Window::SITE)?;
            let query = (1_u64, crate_at(start as f64));
            Ok(r.probe::<Crates>(site, query)?.len() as u64)
        })
        .bind_producer::<Sign>(move |r, id| {
            painted
                .lock()
                .unwrap()
                .1
                .push(r.read_field(id, Window::START)?);
            Ok(r.output::<Held>(id)?.unwrap_or_default() * 2)
        })
        .bind_recipe::<Survey>(|c, height| {
            let query = (1_u64, crate_at(height.0 as f64));
            Ok(c.probe::<Crates>(query)?.len() as u64)
        })
        .open()
        .unwrap()
        .0
}

fn crate_at(low: f64) -> SpatialBox<3> {
    SpatialBox::new([low; 3], [low + 1.; 3]).unwrap()
}

/// What ran since the last call, each list sorted.
fn taken(ran: &Ran) -> (Vec<u64>, Vec<u64>) {
    let mut ran = std::mem::take(&mut *ran.lock().unwrap());
    ran.0.sort_unstable();
    ran.1.sort_unstable();
    ran
}

fn act(s: &Session<Yard>, ops: Vec<YardOp>) -> YardOut {
    s.act(Move {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
}

type Placed = (EntityRef<Site>, EntityRef<Crate>, Vec<EntityRef<Window>>);

/// One crate at `low` and a window every ten metres.
fn furnished(s: &Session<Yard>, windows: u64, low: f64) -> Placed {
    let out = act(
        s,
        vec![YardOp::Furnish {
            windows,
            low: worth_query_decl::CanonicalF64::from_f64(low).unwrap(),
        }],
    );
    (
        out.sites[0],
        out.crates[0],
        out.windows.into_iter().collect(),
    )
}

fn stats(home: &Home<Yard>) -> ProducerStats {
    worth_query_ops::OpsHome::new(home)
        .diagnostics()
        .settlement_stats::<Held>(None)
        .unwrap()
}

#[test]
fn a_box_moved_among_a_thousand_windows_runs_the_one_it_left_and_the_one_it_entered() {
    let ran = Ran::default();
    let home = yard(&RamDisk::new(), &ran);
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (_, moved, windows) = furnished(&s, 1_000, 120.);
    taken(&ran);
    let before = stats(&home);
    act(
        &s,
        vec![YardOp::SetCrateArea {
            item: moved,
            area: crate_at(7_450.),
        }],
    );
    assert_eq!(taken(&ran), (vec![120, 7_450], vec![120, 7_450]));
    let work = stats(&home).since(before).unwrap();
    assert_eq!(
        (work.settlement.executions, work.settlement.early_cutoffs),
        (2, 0)
    );
    // The operator's count holds every other window of that floor.
    assert_eq!(work.settlement.footprint_skips, 998);
    let pin = s.pin().unwrap();
    let count = |n: usize| pin.output::<Held>(windows[n]).unwrap();
    assert_eq!(
        [count(12), count(745), count(13)],
        [Some(0), Some(1), Some(0)]
    );
}

#[test]
fn a_box_that_takes_another_ones_place_stops_at_the_equal_count() {
    let ran = Ran::default();
    let home = yard(&RamDisk::new(), &ran);
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let (site, first, _) = furnished(&s, 3, 10.);
    let (floor, area) = (1, crate_at(500.));
    let second = act(&s, vec![YardOp::InsertCrate { site, floor, area }]).crates[0];
    taken(&ran);
    // A move within the window changes nothing it counts.
    act(
        &s,
        vec![YardOp::SetCrateArea {
            item: first,
            area: crate_at(10.5),
        }],
    );
    assert_eq!(taken(&ran), (vec![], vec![]));
    let before = stats(&home);
    act(
        &s,
        vec![
            YardOp::SetCrateArea {
                item: first,
                area: crate_at(700.),
            },
            YardOp::SetCrateArea {
                item: second,
                area: crate_at(10.),
            },
        ],
    );
    assert_eq!(taken(&ran), (vec![10], vec![]));
    let work = stats(&home).since(before).unwrap();
    assert_eq!(
        (work.settlement.executions, work.settlement.early_cutoffs),
        (1, 1)
    );
}

#[test]
fn a_dropped_preview_leaves_the_runs_and_outputs_of_a_home_that_never_made_one() {
    let observe = |previewed: bool| {
        let ran = Ran::default();
        let home = yard(&RamDisk::new(), &ran);
        let who = principal(&home, "editor", EDITOR);
        let s = home.session(who).unwrap();
        let (site, moved, windows) = furnished(&s, 4, 0.);
        if previewed {
            // One window reads another range and the crate reaches it.
            let staged = s
                .prepare_preview(
                    &s.plan(Move {
                        ops: worth_query_decl::BoundedVec::new(vec![
                            YardOp::SetWindowStart {
                                window: windows[3],
                                start: 90,
                            },
                            YardOp::SetCrateArea {
                                item: moved,
                                area: crate_at(90.),
                            },
                        ])
                        .unwrap(),
                    })
                    .unwrap(),
                    None,
                    |_, _| Ok(()),
                )
                .unwrap();
            drop(staged);
            assert_eq!(taken(&ran).0.last(), Some(&90));
        }
        taken(&ran);
        let mut seen = Vec::new();
        for low in [30., 90., 20.] {
            let before = stats(&home);
            act(
                &s,
                vec![YardOp::SetCrateArea {
                    item: moved,
                    area: crate_at(low),
                }],
            );
            let pin = s.pin().unwrap();
            let counts: Vec<_> = windows
                .iter()
                .map(|id| pin.output::<Held>(*id).unwrap())
                .collect();
            seen.push((taken(&ran), stats(&home).since(before).unwrap(), counts));
        }
        let (floor, area) = (1, crate_at(0.));
        act(&s, vec![YardOp::InsertCrate { site, floor, area }]);
        (seen, taken(&ran))
    };
    let plain = observe(false);
    assert_eq!(plain.0[0].0, (vec![0, 30], vec![0, 30]));
    assert_eq!(plain.0[1].0, (vec![30], vec![30]));
    assert_eq!(observe(true), plain);
}

#[test]
fn a_reopened_home_runs_nothing_until_a_box_moves_and_then_the_same_windows() {
    let observe = |reopened: bool| {
        let disk = RamDisk::new();
        let ran = Ran::default();
        let home = yard(&disk, &ran);
        let who = principal(&home, "editor", EDITOR);
        let s = home.session(who).unwrap();
        let (_, moved, _) = furnished(&s, 200, 50.);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        taken(&ran);
        let (home, s) = if reopened {
            drop(s);
            home.close().unwrap();
            drop(home);
            let home = yard(&disk, &ran);
            assert_eq!(taken(&ran), (vec![], vec![]), "opening ran a producer");
            let s = home.session(who).unwrap();
            (home, s)
        } else {
            (home, s)
        };
        // Out of its window, into one that held nothing, and past the last.
        let moves = [1_230., 1_234., 5_000.];
        let runs = moves.map(|low| {
            act(
                &s,
                vec![YardOp::SetCrateArea {
                    item: moved,
                    area: crate_at(low),
                }],
            );
            taken(&ran)
        });
        drop(home);
        runs
    };
    let plain = observe(false);
    assert_eq!(plain[0].0, [50, 1_230]);
    assert_eq!(observe(true), plain);
}

/// Everything a principal who may not see `EDITED_ELSEWHERE[0]` can observe
/// while a crate there enters, crosses and leaves the box they ask about.
fn unseen(low: f64) -> Vec<(usize, u64, u64, ProducerStats, Vec<usize>, String)> {
    let hidden = EDITED_ELSEWHERE[0];
    let ran = Ran::default();
    let hooks = YardHooks::default();
    let home = yard_with_hooks(&RamDisk::new(), &ran, hooks.clone());
    let who = principal(&home, "editor", EDITOR);
    let elsewhere = GrantTarget::Scope(hidden);
    grant(&home, ("elsewhere", who), EDITOR, elsewhere);
    let author = home.session(who).unwrap();
    let writer = principal(&home, "reader", &[Ability::Read, Ability::Write]);
    let reader = home.session(writer).unwrap();
    let (_, _, _) = furnished(&author, 1, 0.);
    let secret = act(
        &author,
        vec![YardOp::InsertScopedSiteAndCrate {
            scope: hidden.get(),
            name: 2,
            low: worth_query_decl::CanonicalF64::from_f64(500.).unwrap(),
        }],
    )
    .crates[0];
    let query = (1_u64, crate_at(0.));
    let mut seen = Vec::new();
    for to in [low, low + 0.5, 500.] {
        let answers = Arc::new(Mutex::new(Vec::new()));
        {
            let answers = answers.clone();
            let home = home.clone();
            *hooks.on_probe.lock().unwrap() = Some(Box::new(move |found| {
                let mut log = answers.lock().unwrap();
                log.push(found);
                if log.len() == 1 {
                    act(
                        &home.session(who)?,
                        vec![YardOp::SetCrateArea {
                            item: secret,
                            area: crate_at(to),
                        }],
                    );
                }
                Ok(())
            }));
        }
        let (_, commit) = reader
            .observe_publication(|session| {
                session.act(Move {
                    ops: worth_query_decl::BoundedVec::new(vec![YardOp::ProbeCratesAndHook])
                        .unwrap(),
                })
            })
            .map(|(made, receipt)| (made, receipt.unwrap()))
            .unwrap();
        *hooks.on_probe.lock().unwrap() = None;
        let answers = answers.lock().unwrap().clone();
        assert_eq!(usize::from(commit.attempts()), answers.len());
        let pin = reader.pin().unwrap();
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .question_stats::<Survey>(&pin, None)
            .unwrap();
        let ask = || home.save::<Survey>(&pin, Height(0)).unwrap();
        let (counted, runs) = runs::<_, Survey, _>(&home, &pin, ask);
        let named = pin.view(secret).map(|_| ()).unwrap_err();
        seen.push((
            pin.probe::<Crates>(query).unwrap().len(),
            counted,
            runs,
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .question_stats::<Survey>(&pin, None)
                .unwrap(),
            answers,
            format!("{named:?}"),
        ));
    }
    seen
}

#[test]
fn a_box_the_reader_may_not_see_changes_no_answer_retry_error_or_count() {
    let inside = unseen(0.);
    assert_eq!(inside, unseen(300.));
    let runs: Vec<_> = inside.iter().map(|seen| seen.2).collect();
    assert_eq!(runs, [1, 0, 0]);
    assert!(inside.iter().all(|seen| seen.0 == 1 && seen.4 == [1]));
}
