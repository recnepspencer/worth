use super::*;

#[test]
fn the_last_deletion_empties_the_range() {
    let lean = include_str!(
        "../../../../../../proofs/lean/composition/ordered_settlement/OrderedSettlement.lean"
    );
    let expected =
        include_str!("../../../../../../proofs/quint/relational/completion_frontier.itf.json");
    for reverse in [false, true] {
        let calls = Arc::<[AtomicUsize; 3]>::default();
        let (_home, s) = ranges(calls.clone());
        let who = s.principal();
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 2,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
        calls[2].store(0, SeqCst);
        let ((track, a, b), _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let track = d.insert(Track {
                    calendar: 1,
                    support: 0,
                })?;
                Ok((
                    track,
                    d.insert(booking(track, 0, 0, 12, 0.1))?,
                    d.insert(booking(track, 1, 0, 12, 0.1))?,
                ))
            })
            .and_then(Acted::executed)
            .unwrap();
        let mut trace = Vec::new();
        let mut answers = Vec::new();
        for (i, remove) in [
            None,
            Some(if reverse { b } else { a }),
            Some(if reverse { a } else { b }),
        ]
        .into_iter()
        .enumerate()
        {
            if let Some(id) = remove {
                s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(id))
                    .and_then(Acted::executed)
                    .unwrap();
            }
            let seen = s.pin().unwrap().produced::<Count>(track).unwrap().unwrap();
            let runs = calls[0].swap(0, SeqCst);
            trace.push(format!(r##"    {{ "#meta": {{ "index": {} }}, "seen": {{ "#bigint": "{seen}" }}, "runs": {{ "#bigint": "{runs}" }} }}"##,i+1));
            answers.push(seen);
        }
        assert_eq!(answers, [2, 1, 0]);
        assert!(lean.contains(&format!(
            "def completionVector : List Nat := {}",
            format!("{answers:?}").replace(' ', "")
        )));
        assert_eq!(calls[2].load(SeqCst), 0);
        assert_eq!(
            trace.join(",\n"),
            expected
                .lines()
                .skip(5)
                .take(3)
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

#[test]
fn an_empty_range_is_still_a_dependency() {
    let calls = Arc::<[AtomicUsize; 3]>::default();
    let (_home, s) = ranges(calls.clone());
    let who = s.principal();
    let (track, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 0,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(s.pin().unwrap().produced::<Count>(track).unwrap(), Some(0));
    calls[0].store(0, SeqCst);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(booking(track, 1, 0, 12, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(calls[0].load(SeqCst), 1);
    assert_eq!(s.pin().unwrap().produced::<Count>(track).unwrap(), Some(1));
}

#[test]
fn an_unranked_emitted_link_requires_a_completed_writer_even_on_a_miss() {
    let calls = Arc::new(AtomicUsize::new(0));
    let runs = calls.clone();
    let home = Home::<Links>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Assigned>(move |r, id| {
            runs.fetch_add(1, SeqCst);
            Ok(r.outgoing::<Assignment>(id)?.len() as u64)
        })
        .produce::<Undeclared>(|r, id| {
            if r.field(id, Booking::POSITION)? == 1 {
                let _caught = r.scoped::<Attempt>().outgoing::<Assignment>(id);
            }
            Ok(0)
        })
        .produce_rows::<Place>(|r, id, rows| {
            let track = r.field(id, Booking::TRACK)?;
            rows.link::<Assignment>(id.into(), track.into())?;
            Ok(1)
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "editor", EDITOR);
    let s = home.session(who).unwrap();
    let ((track, id), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 0,
            })?;
            Ok((track, d.insert(booking(track, 0, 0, 12, 0.1))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = s.pin().unwrap();
    assert_eq!(before.produced::<Assigned>(id).unwrap(), Some(1));
    assert_eq!(calls.load(SeqCst), 1);
    let result = s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(booking(track, 1, 0, 12, 0.1))
    });
    assert!(
        matches!(
            &result,
            Err(Error::ProducerDefect {
                defect: worth_query_host::ProducerDefect::Undeclared,
                ..
            })
        ),
        "{result:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before.commit());
}
