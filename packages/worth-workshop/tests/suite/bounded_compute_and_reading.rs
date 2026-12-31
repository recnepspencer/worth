//! A desk's background tally and memoized readings, written against the
//! public facades alone. The tally runs as a managed job whose budget the
//! home narrows to its operator ceiling, and a job that ignores a refused
//! charge still fails. A reading over the rows it names survives an edit
//! of another row; a whole-table reading of the same table does not.
use crate::suite::one_job::AskOnce;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use worth_query_host::Interruption;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BoundedVec, BranchAuthorization, EntityRef, RebacPolicy,
    Rights, ScopeKey, Timestamp, WorthEntity,
};
use worth_query_host::{
    Acted, ChargedBytes, Draft, Error, ExecutionBudget, ExecutionStop, Grant, GrantTarget, HomeId,
    QueryOptions, Run, Session, SnapshotRead, Work, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{CancellationSource, PinnedSnapshotOpsExt};

use super::desk_world::Test;

#[derive(WorthEntity)]
#[worth(name = "bench.crate")]
pub struct Crate {
    pub label: BoundedString<16>,
    pub weight: u64,
}

#[worth_query_host::action(as = Pack, name = "bench.pack", writes(Crate))]
pub fn pack_action(
    w: &mut Draft<'_, Bench, Pack>,
    weights: BoundedVec<u64, 16>,
) -> Result<Vec<EntityRef<Crate>>, Error> {
    let mut out = Vec::new();
    for &weight in weights.as_slice() {
        let label = BoundedString::new("crate")?;
        out.push(w.insert(Crate { label, weight })?);
    }
    Ok(out)
}

#[worth_query_host::action(name = "bench.reweigh", subject = target, writes(Crate::WEIGHT))]
pub fn reweigh(
    w: &mut Draft<'_, Bench, Reweigh>,
    target: EntityRef<Crate>,
    weight: u64,
) -> Result<(), Error> {
    w.set(target, Crate::WEIGHT, weight)
}

#[derive(
    Clone, Debug, PartialEq, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthQuestion,
)]
#[worth(name = "bench.selection")]
pub struct Selection {
    named: EntityRef<Crate>,
    all: bool,
}

#[derive(worth_query_decl::WorthQuery)]
#[worth(name = "bench.all", from = Crate, public, order_by(label))]
pub struct Packed;

/// The weight a reader sees.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "bench.weight", question = Selection, output = u64, reads(Crate::LABEL), memo = none)]
pub struct Weight;

worth_program! {
    pub struct Bench;
    name: "bench",
    version: 1,



    declare: [Packed, Crate, Weight, Pack, Reweigh],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn budget(units: u64, bytes: u64) -> Test<ExecutionBudget> {
    let ceiling = |n| NonZeroU64::new(n).ok_or("a positive ceiling");
    Ok(ExecutionBudget::bounded(ceiling(units)?, ceiling(bytes)?))
}

/// A packer on a bench home whose jobs spend at most `max_job`.
fn packer(max_job: ExecutionBudget, runs: Arc<AtomicU64>) -> Test<Session<Bench>> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), clock, CursorKey::new([9; 32]))
        .execution(worth_query_open::ExecutionProfile {
            managed_jobs: max_job,
            ..Default::default()
        });
    let (home, _) =
        worth_query_open::HomeBuilder::<Bench>::new(RamMedia::new(&RamDisk::new()), config)
            .bind_recipe::<Weight>(move |reads, selection| {
                runs.fetch_add(1, Ordering::Relaxed);
                let named = selection.named;
                if selection.all {
                    for row in reads.query_with(Packed, QueryOptions::All)?.into_rows() {
                        if row.id()? == named {
                            return Ok(row.view()?.weight);
                        }
                    }
                    Err(Error::not_found_entity(named.id()).into())
                } else {
                    Ok(reads.view(named)?.weight)
                }
            })
            .open()?;
    let packer = home.govern(|tx| tx.set_principal(b"packer", true))?.0;
    let data = Rights::of(&[Ability::Read, Ability::Write]);
    let branch = Rights::of(&[Ability::Enter, Ability::Commit]);
    let scope = GrantTarget::Scope(ScopeKey::DEFAULT);
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"packer"),
            packer,
            data,
            scope,
        ))
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"packer@main"),
            packer,
            branch,
            GrantTarget::Branch(MAIN),
        ))
    })?;
    Ok(home.session(packer)?)
}

/// Packs crates of `weights`, returning the first two.
fn pack(session: &Session<Bench>, weights: &[u64]) -> Test<Vec<EntityRef<Crate>>> {
    let packed = session.act(Run::fresh(Pack {
        weights: BoundedVec::new(weights.to_vec())?,
    }));
    Ok(packed.and_then(Acted::executed)?.0)
}

/// The run's refusal, if it refused.
fn stop<R>(run: Result<R, Error>) -> Option<ExecutionStop> {
    match run.err()?.interruption()? {
        Interruption::Cancelled => Some(ExecutionStop::Cancelled),
        Interruption::TimedOut => Some(ExecutionStop::TimedOut),
        Interruption::BudgetExceeded => Some(ExecutionStop::BudgetExceeded),
        Interruption::NestedBudgetExceeded => Some(ExecutionStop::NestedBudgetExceeded),
        Interruption::WorkerPanicked => Some(ExecutionStop::WorkerPanicked),
        Interruption::Storage => None,
    }
}

#[test]
fn a_desk_tally_spends_within_the_operator_ceiling_and_cannot_hide_an_overrun() -> Test {
    let runs = Arc::new(AtomicU64::new(0));
    let session = packer(budget(10, 4_096)?, runs.clone())?;
    let crates = pack(&session, &[4, 4, 4])?;
    let job = session.pin()?.compute_job(
        budget(1_000_000, 1 << 20)?,
        CancellationSource::new().token(),
    )?;
    let tally = |swallow: bool| {
        job.run(|ctx| {
            let pin = ctx.snapshot();
            let weights = ctx.work().map_ordered(&crates, |piece, &id| {
                let weight = pin.row(id)?.weight;
                match piece.charge(weight, ChargedBytes::ZERO) {
                    Ok(()) => Ok(weight),
                    // A careless tally counts a refused crate as empty.
                    Err(_) if swallow => Ok(0),
                    Err(refused) => Err(Error::from(refused)),
                }
            })?;
            Ok(weights.iter().sum::<u64>())
        })
    };
    let ceilings = |work: &Work| {
        (
            work.work_unit_ceiling(),
            worth_query_host::Work::byte_ceiling(work),
        )
    };
    assert_eq!(
        job.run(|ctx| Ok(ceilings(ctx.work())))?.0,
        (Some(10), Some(ChargedBytes::new(4_096)))
    );
    assert_eq!(stop(tally(false)), Some(ExecutionStop::BudgetExceeded));
    assert_eq!(stop(tally(true)), Some(ExecutionStop::BudgetExceeded));
    let light = session
        .pin()?
        .compute_job(budget(8, 4_096)?, CancellationSource::new().token())?;
    let (sum, ledger) = light.run(|ctx| {
        let pin = ctx.snapshot();
        let weights =
            ctx.work()
                .map_ordered(crates.get(..2).unwrap_or_default(), |piece, &id| {
                    let weight = pin.row(id)?.weight;
                    piece.charge(weight, ChargedBytes::ZERO)?;
                    Ok::<_, Error>(weight)
                })?;
        Ok(weights.iter().sum::<u64>())
    })?;
    assert_eq!((sum, ledger.work_units()), (8, 8));
    Ok(())
}

#[test]
fn a_row_reading_survives_an_edit_a_whole_table_reading_does_not() -> Test {
    let runs = Arc::new(AtomicU64::new(0));
    let session = packer(budget(10, 4_096)?, runs.clone())?;
    let packed = pack(&session, &[1, 2])?;
    let (Some(&named), Some(&other)) = (packed.first(), packed.get(1)) else {
        return Err("two crates".into());
    };
    let read = |all| session.pin()?.once::<Weight>(Selection { named, all });
    let both = || -> Test<u64> {
        let before = runs.load(Ordering::Relaxed);
        let by_rows = read(false)?;
        assert_eq!(by_rows, read(true)?);
        Ok(runs.load(Ordering::Relaxed) - before)
    };
    assert_eq!(both()?, 2, "both readings ran once");
    assert_eq!(both()?, 0, "both were reused");
    session
        .act(Run::fresh(Reweigh {
            target: other,
            weight: 7,
        }))
        .and_then(Acted::executed)?;
    assert_eq!(both()?, 1, "only the whole-table reading ran again");
    Ok(())
}
