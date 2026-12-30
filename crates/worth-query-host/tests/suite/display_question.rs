//! Work follows one disclosed field and a predicate that starts empty.
use super::fixture::{editor_home, entrant, Cad, Part, PartCount, PartsAtX};
use super::live_frames::{edit, install, offered, vector};
use super::live_queries::insert;
use worth_query_decl::EntityRef;
use worth_query_host::{
    Accepted, Confined, DisplayProducer, DisplayQuestion, Error, ExecutionStop, JobEnd, JobStanding,
};

#[path = "../../../worth-signal/tests/suite/quint_traces/itf.rs"]
mod itf;

impl DisplayProducer for PartCount {
    type Program = Cad;
    type Subject = Part;
    type Answer = i64;

    fn read(r: &Confined<'_, Cad>, row: EntityRef<Part>) -> Result<u64, Error> {
        let x = r.field(row, Part::X)?.present().unwrap();
        let pending = r.query_all(PartsAtX { x: -1 })?;
        Ok(x as u64 + pending.len() as u64)
    }
}

#[test]
fn edit_while_screening() {
    let (_home, s) = editor_home();
    let row = insert(&s, "subject", 1);
    let mut d = s.live_display().unwrap();
    install(&mut d);
    let mut q = DisplayQuestion::<PartCount>::new();
    let mut launches = Vec::new();
    let mut trace = Vec::new();
    let mut ask = |q: &mut DisplayQuestion<PartCount>, shown: &_| {
        q.want(shown, row, |ticket, input, stop| {
            launches.push((ticket, input, stop));
            Ok(())
        })
        .unwrap();
        trace.push(launches.len() as u64);
    };
    ask(&mut q, d.shown().unwrap());
    edit(&s, row, Part::Y, 3);
    let next = offered(&mut d);
    assert_eq!(q.standing(next.shown()).unwrap(), None);
    ask(&mut q, next.shown());
    assert_eq!(q.standing(d.shown().unwrap()).unwrap(), None);
    assert_eq!(d.accept(next).unwrap(), Accepted::Shown);
    edit(&s, row, Part::X, 7);
    install(&mut d);
    ask(&mut q, d.shown().unwrap());
    assert_eq!(trace, vector("carryVector"));
    let [(early, one, old), (current, seven, live)]: [_; 2] = launches
        .try_into()
        .unwrap_or_else(|_| panic!("two launches"));
    assert!(old.is_cancelled() && !live.is_cancelled());
    assert_eq!((one, seven), (1, 7));
    let mut answers = Vec::new();
    for (ticket, value) in [(early, one), (current, seven)] {
        q.finish(ticket, JobEnd::Answered(value as i64)).unwrap();
        answers.push(match q.standing(d.shown().unwrap()).unwrap().unwrap() {
            JobStanding::Running => 0,
            JobStanding::Answered(n) => *n as u64,
            JobStanding::Failed | JobStanding::Stopped(_) => panic!("unexpected end"),
        });
    }
    assert_eq!(answers, vector("jobVector"));
    insert(&s, "unrelated", 9);
    install(&mut d);
    let shown = d.shown().unwrap();
    q.want(shown, row, |_, _, _| panic!("restarted")).unwrap();
    assert_eq!(q.standing(shown).unwrap(), Some(JobStanding::Answered(&7)));
    insert(&s, "entrant", -1);
    install(&mut d);
    let shown = d.shown().unwrap();
    q.want(shown, row, |_, value, _| {
        assert_eq!(value, 8);
        Ok(())
    })
    .unwrap();
    assert!(live.is_cancelled());
    assert_eq!(q.standing(shown).unwrap(), Some(JobStanding::Running));
}

#[test]
fn launch_failure_leaves_nothing_running() {
    let (_home, s) = editor_home();
    let row = insert(&s, "subject", 1);
    let shown = s.durable_shown().unwrap();
    let mut q = DisplayQuestion::<PartCount>::new();
    let mut failed = None;
    assert!(q
        .want(&shown, row, |ticket, _, stop| {
            failed = Some((ticket, stop));
            Err(Error::ObservationUnavailable)
        })
        .is_err());
    let (ticket, stop) = failed.unwrap();
    assert!(stop.is_cancelled());
    q.finish(ticket, JobEnd::Answered(3)).unwrap();
    q.want(&shown, row, |_, _, _| panic!("implicit retry"))
        .unwrap();
    assert_eq!(q.standing(&shown).unwrap(), Some(JobStanding::Failed));
    q.withdraw();
    let mut started = None;
    q.want(&shown, row, |ticket, _, stop| {
        started = Some((ticket, stop));
        Ok(())
    })
    .unwrap();
    let (ticket, stop) = started.unwrap();
    q.finish(ticket, JobEnd::Stopped(ExecutionStop::TimedOut))
        .unwrap();
    assert_eq!(
        q.standing(&shown).unwrap(),
        Some(JobStanding::Stopped(ExecutionStop::TimedOut))
    );
    q.withdraw();
    assert!(stop.is_cancelled());
    assert_eq!(q.standing(&shown).unwrap(), None);
}

#[test]
fn a_supplier_cannot_reuse_the_editors_question_or_distinguish_a_hidden_subject() {
    let (home, s) = editor_home();
    let supplier = home.session(entrant(&home, "supplier")).unwrap();
    let absent = supplier.durable_shown().unwrap();
    let row = insert(&s, "subject", 1);
    let shown = s.durable_shown().unwrap();
    let hidden = supplier.durable_shown().unwrap();
    let mut q = DisplayQuestion::<PartCount>::new();
    let mut worker = None;
    q.want(&shown, row, |ticket, _, stop| {
        worker = Some((ticket, stop));
        Ok(())
    })
    .unwrap();
    let (ticket, stop) = worker.unwrap();
    q.finish(ticket, JobEnd::Answered(5)).unwrap();
    for other in [&hidden, &absent] {
        assert_eq!(q.standing(other).unwrap(), None);
        assert!(
            matches!(q.want(other, row, |_, _, _| panic!("hidden launch")), Err(Error::NotFound(id)) if id == row.id())
        );
        assert!(stop.is_cancelled());
        assert_eq!(q.standing(&shown).unwrap(), None);
    }
}

#[test]
fn a_late_reply_cannot_land_after_subject_reuse() {
    use itf::{int, itf, record, same_as_committed};
    let (_home, s) = editor_home();
    let a = insert(&s, "A", 1);
    let b = insert(&s, "B", 2);
    let shown = s.durable_shown().unwrap();
    let mut jobs = DisplayQuestion::<PartCount>::new();
    let mut tickets = Vec::new();
    let mut states = Vec::new();
    let mut key = 0;
    for (event, arg) in [
        ("start", 0),
        ("want", 1),
        ("want", 2),
        ("want", 1),
        ("finish", 1),
        ("finish", 2),
        ("finish", 0),
    ] {
        if event == "want" {
            jobs.want(
                &shown,
                if arg == 1 { a } else { b },
                |ticket, value, stop| {
                    key = value as i64;
                    tickets.push(Some((ticket, stop)));
                    Ok(())
                },
            )
            .unwrap();
        } else if event == "finish" {
            let (ticket, stop) = tickets[usize::try_from(arg).unwrap()].take().unwrap();
            assert_eq!(stop.is_cancelled(), arg != 2);
            jobs.finish(ticket, JobEnd::Answered(arg)).unwrap();
        }
        let answer = match jobs.standing(&shown).unwrap() {
            None if event == "start" => -1,
            Some(JobStanding::Running) => -1,
            Some(JobStanding::Answered(value)) => *value,
            other => panic!("unexpected standing {other:?}"),
        };
        states.push(vec![(
            "trace",
            record(&[
                ("event", format!("\"{event}\"")),
                ("arg", int(arg)),
                ("key", int(key)),
                ("answer", int(answer)),
            ]),
        )]);
    }
    assert_eq!(
        jobs.standing(&shown).unwrap(),
        Some(JobStanding::Answered(&2))
    );
    same_as_committed(
        "latest_job.itf.json",
        include_str!("../../../../proofs/quint/conformance/latest_job.itf.json"),
        &itf(&states),
    );
}

#[test]
fn a_reply_needs_its_own_offer_and_current_authority() {
    use super::fixture::{principal, SCOPE, VIEWER};
    use worth_query_host::GrantTarget;
    let (home, editor) = editor_home();
    let row = insert(&editor, "subject", 1);
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let mut d = reader.live_display().unwrap();
    let offer = offered(&mut d);
    let mut q = DisplayQuestion::<PartCount>::new();
    let mut launched = None;
    q.want(offer.shown(), row, |ticket, _, stop| {
        launched = Some((ticket, stop));
        Ok(())
    })
    .unwrap();
    let (ticket, stop) = launched.unwrap();
    q.finish(ticket, JobEnd::Answered(5)).unwrap();
    let other = reader.durable_shown().unwrap();
    assert_eq!(other.head(), offer.shown().head());
    assert_eq!(q.standing(&other).unwrap(), None);
    let retry = offered(&mut d);
    assert_eq!(q.standing(retry.shown()).unwrap(), None);
    q.want(retry.shown(), row, |_, _, _| panic!("restarted"))
        .unwrap();
    assert_eq!(
        q.standing(retry.shown()).unwrap(),
        Some(JobStanding::Answered(&5))
    );
    assert_eq!(d.accept(retry).unwrap(), Accepted::Shown);
    let g = home.governance();
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"reader"))
        .unwrap();
    assert_eq!(q.standing(d.shown().unwrap()).unwrap(), None);
    assert!(d.withdrawn().unwrap());
    q.withdraw();
    assert!(stop.is_cancelled());
}
