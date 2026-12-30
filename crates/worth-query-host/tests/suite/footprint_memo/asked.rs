//! Installed questions exercise actual admission, publication and reopen.
use super::{
    config, parts, principal, Acted, Cad, Edit, EntityRef, Error, Home, MemoBudget, Part,
    PartCount, Run,
};
use crate::suite::fixture::{budget, OWNER};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    Answer::{Answered, Declined},
    WorthBinaryValue, WorthQuestion, WorthRecipe,
};
use worth_query_host::{
    CancellationSource, EntityId, ExecutionStop, RamDisk, RamMedia, RecipeContext, Session, Stop,
    MAIN,
};

const BAND: u8 = 0;
const SWITCH: u8 = 1;
const WIDE: u8 = 2;
const CYCLE: u8 = 3;
const IGNORE_STOP: u8 = 4;
const SIBLING: u8 = 5;
const STOP_AFTER_CHILD: u8 = 6;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "cad.price.question")]
pub struct Price {
    row: EntityId,
    depth: u32,
    mode: u8,
    choices: Vec<EntityId>,
}
impl WorthQuestion for Price {
    fn about(&self) -> Option<EntityId> {
        Some(self.row)
    }
}
impl WorthRecipe for PartCount {
    type Question = Price;
    type Rejection = u64;
}

fn price(row: EntityRef<Part>, depth: u32) -> Price {
    Price {
        row: row.id(),
        depth,
        mode: BAND,
        choices: vec![],
    }
}

type Log = Arc<Mutex<Vec<(EntityId, u32)>>>;
fn open(disk: &RamDisk, log: &Log, entries: usize) -> Home<Cad> {
    let log = log.clone();
    Home::<Cad>::builder(
        RamMedia::new(disk),
        config().memo_budget(MemoBudget::entries(entries.try_into().unwrap())),
    )
    .recipe::<PartCount>(async move |mut ctx: RecipeContext<'_, Cad>, q: Price| {
        log.lock().unwrap().push((q.row, q.depth));
        match q.mode {
            SWITCH => {
                let Answered(i) = ctx
                    .ask::<PartCount>(Price {
                        mode: BAND,
                        depth: 0,
                        choices: vec![],
                        ..q.clone()
                    })
                    .await?
                else {
                    return Ok(Declined(0));
                };
                let row = q.choices[i as usize];
                ctx.ask::<PartCount>(Price {
                    row,
                    mode: BAND,
                    depth: 0,
                    choices: vec![],
                })
                .await
            }
            WIDE => {
                let mut sum = 0;
                for i in 0..5000 {
                    let row = if i == 2500 { q.row } else { q.choices[0] };
                    if let Answered(n) = ctx
                        .ask::<PartCount>(Price {
                            row,
                            depth: i,
                            mode: SIBLING,
                            choices: vec![],
                        })
                        .await?
                    {
                        sum += n;
                    }
                }
                Ok(Answered(sum))
            }
            CYCLE => ctx.ask::<PartCount>(q).await,
            IGNORE_STOP => {
                let _ = ctx.charge(4, 0);
                Ok(Declined(9))
            }
            STOP_AFTER_CHILD => {
                let answer = ctx
                    .ask::<PartCount>(price(EntityRef::new(q.row)?, 0))
                    .await?;
                let _ = ctx.charge(4, 0);
                Ok(answer)
            }
            _ if q.depth > 0 && q.mode != SIBLING => {
                ctx.ask::<PartCount>(Price {
                    depth: q.depth - 1,
                    ..q
                })
                .await
            }
            _ => {
                let row = EntityRef::<Part>::new(q.row)?;
                let part = ctx.row_dynamic(row)?.ok_or(Error::NotFound(q.row))?;
                if part.x < 0 {
                    Ok(Declined(part.x.unsigned_abs()))
                } else {
                    Ok(Answered(part.x as u64 / 10))
                }
            }
        }
    })
    .open()
    .unwrap()
    .0
}

fn edit(s: &Session<Cad>, row: EntityRef<Part>, x: i64) {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| d.set(row, Part::X, x))
        .and_then(Acted::executed)
        .unwrap();
}

fn runs(log: &Log) -> Vec<u32> {
    std::mem::take(&mut *log.lock().unwrap())
        .into_iter()
        .map(|(_, depth)| depth)
        .collect()
}

#[test]
fn changed_leaf_stops_at_equal_band_and_crosses_both_ancestors() {
    let log = Log::default();
    let home = open(&RamDisk::new(), &log, 32);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let row = parts(&s, 1)[0];
    let ask = || s.pin().unwrap().ask::<PartCount>(price(row, 2)).unwrap();
    assert_eq!(ask(), Answered(0));
    assert_eq!(runs(&log), [2, 1, 0]);
    edit(&s, row, 7);
    assert_eq!(ask(), Answered(0));
    assert_eq!(runs(&log), [0]);
    assert_eq!(ask(), Answered(0));
    assert!(runs(&log).is_empty());
    edit(&s, row, 12);
    assert_eq!(ask(), Answered(1));
    assert_eq!(runs(&log), [0, 1, 2]);
    s.preview_act::<Edit, _, _>(
        s.principal(),
        None,
        |d| d.set(row, Part::X, 30),
        |(), p| {
            assert_eq!(p.ask::<PartCount>(price(row, 2))?, Answered(3));
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(ask(), Answered(1));
}

#[test]
fn deep_chain_and_domain_refusal_survive_cold_reopen() {
    let disk = RamDisk::new();
    let log = Log::default();
    let home = open(&disk, &log, 4096);
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let row = parts(&s, 1)[0];
    edit(&s, row, -9);
    let q = price(row, 1000);
    assert_eq!(
        home.ask_persisted::<PartCount>(&s.pin().unwrap(), q.clone())
            .unwrap(),
        Declined(9)
    );
    assert_eq!(runs(&log).len(), 1001);
    assert_eq!(
        s.pin().unwrap().ask::<PartCount>(q.clone()).unwrap(),
        Declined(9)
    );
    assert!(runs(&log).is_empty());
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, &log, 4096);
    let s = home.session(who).unwrap();
    assert_eq!(
        s.pin().unwrap().ask::<PartCount>(q.clone()).unwrap(),
        Declined(9)
    );
    assert!(runs(&log).is_empty());
    edit(&s, row, 90);
    assert_eq!(s.pin().unwrap().ask::<PartCount>(q).unwrap(), Answered(9));
    assert_eq!(runs(&log).len(), 1001);
}

#[test]
fn replacing_retired_supplier_skips_the_old_second_question() {
    let log = Log::default();
    let home = open(&RamDisk::new(), &log, 32);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let ids = parts(&s, 3);
    let mut q = price(ids[0], 1);
    q.mode = SWITCH;
    q.choices = vec![ids[1].id(), ids[2].id()];
    edit(&s, ids[2], 37);
    assert_eq!(
        s.pin().unwrap().ask::<PartCount>(q.clone()).unwrap(),
        Answered(0)
    );
    runs(&log);
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.delete(ids[1])?;
        d.set(ids[0], Part::X, 10)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().ask::<PartCount>(q).unwrap(), Answered(3));
    assert!(!log
        .lock()
        .unwrap()
        .iter()
        .any(|(row, _)| *row == ids[1].id()));
}

#[test]
fn cycle_and_stops_leave_no_partial_results() {
    let log = Log::default();
    let home = open(&RamDisk::new(), &log, 32);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let row = parts(&s, 1)[0];
    let pin = s.pin().unwrap();
    assert!(matches!(
        pin.ask::<PartCount>(Price {
            mode: CYCLE,
            ..price(row, 0)
        }),
        Err(Error::CyclicProducerDependency)
    ));
    assert!(matches!(
        pin.ask::<PartCount>(Price {
            choices: vec![row.id(); 256],
            ..price(row, 0)
        }),
        Err(Error::QuestionTooLarge)
    ));
    for units in 0..5 {
        let stop = CancellationSource::new();
        if units == 0 {
            stop.cancel();
        }
        let job = pin
            .compute_job(budget(units.max(1), 1 << 20), stop.token())
            .unwrap();
        let error = job
            .run(|job| job.ask::<PartCount>(price(row, 4)))
            .unwrap_err();
        assert_eq!(
            error.interruption(),
            Some(Stop::Execution(if units == 0 {
                ExecutionStop::Cancelled
            } else {
                ExecutionStop::BudgetExceeded
            }))
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        assert_eq!(home.diagnostics().reading_stats().staged, 0);
    }
    let job = pin
        .compute_job(budget(1, 1 << 20), CancellationSource::new().token())
        .unwrap();
    assert!(job
        .run(|job| job.ask::<PartCount>(Price {
            mode: IGNORE_STOP,
            ..price(row, 0)
        }))
        .is_err());
    assert_eq!(home.memo_stats().unwrap().resident, 0);
    assert_eq!(pin.ask::<PartCount>(price(row, 4)).unwrap(), Answered(0));
}

#[test]
fn a_stop_after_the_child_finishes_discards_the_entire_batch() {
    let log = Log::default();
    let home = open(&RamDisk::new(), &log, 32);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let row = parts(&s, 1)[0];
    let pin = s.pin().unwrap();
    let question = Price {
        mode: STOP_AFTER_CHILD,
        ..price(row, 1)
    };
    // Two recipe entries and four units in the parent after the child.
    for units in 1..6 {
        let job = pin
            .compute_job(budget(units, 1 << 20), CancellationSource::new().token())
            .unwrap();
        let error = job
            .run(|job| job.ask::<PartCount>(question.clone()))
            .unwrap_err();
        assert_eq!(
            error.interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded))
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        let stats = home.diagnostics().reading_stats();
        assert_eq!((stats.staged, stats.answer_bytes), (0, 0));
    }
    runs(&log);
    let job = pin
        .compute_job(budget(6, 1 << 20), CancellationSource::new().token())
        .unwrap();
    assert_eq!(
        job.run(|job| job.ask::<PartCount>(question.clone()))
            .unwrap()
            .0,
        Answered(0)
    );
    assert_eq!(runs(&log), [1, 0]);
    assert_eq!(pin.ask::<PartCount>(question).unwrap(), Answered(0));
    assert!(runs(&log).is_empty());
}

#[test]
fn one_of_five_thousand_children_crosses_without_comparing_siblings() {
    let log = Log::default();
    let home = open(&RamDisk::new(), &log, 6000);
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let ids = parts(&s, 2);
    let q = Price {
        row: ids[0].id(),
        depth: 5000,
        mode: WIDE,
        choices: vec![ids[1].id()],
    };
    assert_eq!(
        s.pin().unwrap().ask::<PartCount>(q.clone()).unwrap(),
        Answered(0)
    );
    assert_eq!(runs(&log).len(), 5001);
    let before = home.diagnostics().reading_stats();
    edit(&s, ids[0], 8);
    assert_eq!(s.pin().unwrap().ask::<PartCount>(q).unwrap(), Answered(0));
    assert_eq!(runs(&log), [2500]);
    let after = home.diagnostics().reading_stats();
    assert_eq!(after.compared - before.compared, 1);
    assert_eq!(after.marked - before.marked, 2);
}

#[test]
fn eviction_recomputes_the_missing_leaf_then_reopen_fork_merge_and_undo_reuse_it() {
    let log = Log::default();
    let disk = RamDisk::new();
    let home = open(&disk, &log, 3);
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ids = parts(&s, 2);
    let q = price(ids[0], 2);
    let pin = s.pin().unwrap();
    assert_eq!(pin.ask::<PartCount>(q.clone()).unwrap(), Answered(0));
    assert_eq!(pin.ask::<PartCount>(price(ids[1], 0)).unwrap(), Answered(0));
    runs(&log);
    assert_eq!(
        home.ask_persisted::<PartCount>(&pin, q.clone()).unwrap(),
        Answered(0)
    );
    assert_eq!(runs(&log), [0]);
    drop(pin);
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = open(&disk, &log, 32);
    let s = home.session(who).unwrap();
    let ask = || {
        assert_eq!(
            s.pin().unwrap().ask::<PartCount>(q.clone()).unwrap(),
            Answered(0)
        )
    };
    ask();
    let branch = s.branches().create("other").unwrap();
    s.branches().switch(branch).unwrap();
    edit(&s, ids[1], 100);
    ask();
    s.branches().switch(MAIN).unwrap();
    s.branches().merge_branch(branch, None, None).unwrap();
    ask();
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    ask();
    assert!(runs(&log).is_empty());
}

mod conformance;
mod retention;
