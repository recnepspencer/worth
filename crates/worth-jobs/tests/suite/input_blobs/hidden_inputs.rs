use super::*;

#[test]
fn hidden_missing_undeclared_and_foreign_slots_have_one_refusal() -> Test {
    let w = World::new()?;
    let id = attach(&w, MAIN, None, b"private object")?;
    let second = attach(&w, MAIN, None, b"other object")?;
    request::<Render>(&w, MAIN, &[id, second], w.workload(), 3)?;
    let leased = issue(&w)?;
    request::<Render>(&w, MAIN, &[second], w.workload(), 3)?;
    let other = issue(&w)?;
    let input = first(&leased)?;
    let server = server(&w)?;
    let token = w.jobs.verify(&leased.lease)?;
    let read = |slot| remote(&server, &leased.lease, slot, 0, 32);
    assert_eq!(read(input)?, (200, b"private object".to_vec()));
    assert_eq!(
        read(*leased.blobs.get(1).ok_or("second slot")?)?,
        (200, b"other object".to_vec())
    );
    let refused = (401, Vec::new());
    for slot in [
        first(&other)?,
        JobInput { index: 2, ..input },
        JobInput {
            index: u64::MAX,
            ..input
        },
    ] {
        assert_eq!(read(slot)?, refused);
        assert!(matches!(
            w.jobs.download::<Render>(&token, slot, 0, 32),
            Err(Error::LeaseRefused)
        ));
    }
    w.home
        .session(w.people.ana)?
        .act::<Edit, _>(Run::Fresh, w.people.ana, None, |d| {
            d.set(second, Artifact::DATA, None)
        })?
        .executed()?;
    // The question named both files, so losing one retires all of it.
    let cleared = *leased.blobs.get(1).ok_or("second slot")?;
    let refused = (409, Vec::new());
    assert_eq!(read(cleared)?, refused);
    assert_eq!(read(input)?, refused);
    let g = w.home.governance();
    g.revoke(GrantTarget::Scope(SCOPE), g.grant_id(b"robot"))?;
    assert_eq!(read(cleared)?, refused);
    assert_eq!(read(input)?, refused);
    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 32),
        Err(Error::JobEnded)
    ));
    assert!(self::refused(request::<Render>(
        &w,
        MAIN,
        &[id],
        w.workload(),
        3
    )));
    Ok(())
}
