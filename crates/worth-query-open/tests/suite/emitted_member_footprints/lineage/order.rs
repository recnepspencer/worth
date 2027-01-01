//! A tracer in the publishing stage resolves a name only after the rank
//! of each holder it answers, and catching the refusal never lets it
//! commit: reading a later rank, or its own emission, refuses the commit.
use super::*;

/// Tracing in the publishing stage, falling back to nothing if refused.
fn caught_in_layout(tracer: &Arc<Tracer>) -> Home<Framing> {
    let tracer = tracer.clone();
    let home = builder(&RamDisk::new()).bind_row_producer::<Layout>(move |r, id, rows| {
        Ok(layout(r, id, rows)? + tracer.trace(r, id).unwrap_or(0))
    });
    home.bind_producer::<Trace>(|_, _| Ok(0)).open().unwrap().0
}

fn out_of_order<T: std::fmt::Debug>(result: Result<T, Error>) -> bool {
    matches!(
        &result,
        Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT")
}

/// Member `at` traces stud `a`, which member 1 publishes.
fn tracing(at: usize) -> (World, Arc<Tracer>, Result<worth_query_host::Receipt, Error>) {
    let tracer = Arc::new(Tracer::default());
    let w = setup_in(caught_in_layout(&tracer), &["", "a:5=s", "", ""]);
    tracer.plan(&w, at, &["a"], Selection::All);
    let traced = w.edit(&[(at, Edit::Bias(1))]);
    (w, tracer, traced)
}

#[test]
fn a_name_resolves_only_after_the_rank_of_its_holder() {
    let (w, tracer, traced) = tracing(2);
    traced.unwrap();
    assert_eq!(w.output(2), 1 + tracer.pinned(&w));
    // Before the holder's rank, and at it: its own emission.
    for at in [0, 1] {
        let (w, _, traced) = tracing(at);
        let before = w.s.pin().unwrap().commit();
        assert!(out_of_order(traced), "{at}");
        assert_eq!(w.s.pin().unwrap().commit(), before);
    }
}

/// Moves member `at` to `position`.
fn move_to(w: &World, at: usize, position: u64) -> Result<worth_query_host::Receipt, Error> {
    w.s.observe_publication(|session| {
        session.act(Build {
            ops: worth_query_decl::BoundedVec::new(vec![FrameOp::SetPosition {
                member: w.members[at],
                position,
            }])
            .unwrap(),
        })
    })
    .map_err(worth_query_host::Error::from)
    .map(|(made, receipt)| (made, receipt.unwrap()))
    .map(|(_, receipt)| receipt)
}

#[test]
fn a_rank_move_past_the_tracer_refuses_like_a_forward_read() {
    let (w, tracer, traced) = tracing(2);
    traced.unwrap();
    // Free the first rank.
    move_to(&w, 0, 9).unwrap();
    // The publisher moves past the tracer, or the tracer before it.
    for (at, position) in [(1, 7), (2, 0)] {
        let before = w.s.pin().unwrap().commit();
        assert!(out_of_order(move_to(&w, at, position)), "{at}");
        assert_eq!(w.s.pin().unwrap().commit(), before);
    }
    // Moves that keep the holder strictly first still trace.
    move_to(&w, 2, 8).unwrap();
    move_to(&w, 1, 0).unwrap();
    w.edit(&[(2, Edit::Bias(2))]).unwrap();
    assert_eq!(w.output(2), 2 + tracer.pinned(&w));
}
