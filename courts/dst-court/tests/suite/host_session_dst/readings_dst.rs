//! Exercise the same read through the resident graph and the ordinary pin
//! after every action, including faults and reopens.
use super::program::Seen;
use super::{observe, run, run_matrix, Op, Plan, World};
use crate::suite::one_job;
use dst_court::{Matrix, Rng};
use worth_query_host::{Clock, Reading};

#[test]
fn readings_dst() {
    run_matrix(&Matrix::new("readings_dst", 8, 64), |seed, steps, trace| {
        let limit = usize::try_from(seed % 4 + 1).expect("small budget");
        let budget =
            worth_query_host::MemoBudget::entries(limit.try_into().expect("nonzero limit"));
        let mut worlds = vec![World::with_budget(budget), World::with_budget(budget)];
        let mut plan = Plan::default();
        let mut rng = Rng::new(seed);
        for step in 0..steps {
            let op = Op::draw(&mut rng, &plan);
            trace.op(step, &op);
            let now = worlds[0].clock.wall().expect("manual time").unix_micros();
            let previous: Vec<_> = worlds
                .iter()
                .map(|w| w.editor.pin().ok().map(|p| p.commit()))
                .collect();
            let answers = run(&mut worlds, &plan, &op);
            plan.absorb(&op, &answers, now);
            for (twin, world) in worlds.iter().enumerate() {
                let stats = world.home.diagnostics().reading_stats();
                assert!(
                    stats.nodes <= limit && stats.staged == 0,
                    "seed {seed}, step {step}: {stats:?}"
                );
                for session in [
                    Some(&world.editor),
                    Some(&world.alice),
                    world.feature.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    let Ok(pin) = session.pin() else { continue };
                    let old = previous[twin]
                        .filter(|_| step % 3 == 0)
                        .and_then(|at| session.pin_at(at).ok());
                    for pin in std::iter::once(pin).chain(old) {
                        for pair in &plan.docs {
                            let doc = pair[twin];
                            let (_, direct) = observe::memo(&pin, doc)
                                .unwrap_or_else(|e| panic!("seed {seed}, step {step}: {e}"));
                            let rows = [doc.id()];
                            let direct_read = Reading::for_rows(b"direct", &rows);
                            let answer = one_job::ask::<_, Seen>(&pin, direct_read, |r, _| {
                                if r.exists(doc)? {
                                    Ok(r.view(doc)?.size)
                                } else {
                                    Ok(-1)
                                }
                            })
                            .unwrap_or_else(|e| panic!("seed {seed}, step {step}: {e}"));
                            assert_eq!(answer, direct, "seed {seed}, step {step}");
                        }
                    }
                }
            }
        }
    });
}
