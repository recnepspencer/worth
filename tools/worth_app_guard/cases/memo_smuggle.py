from worth_app_guard.cases import Case

CASES = [
    Case("probe then put", {"src/lib.rs": """
        let probe = job.produce::<Mass>(key, |_, _| Err(Error::NotExecuted { outcome: "probe" }));
        if probe.is_err() {
            let mass = compute(&pin)?;
            job.produce::<Mass>(key, |_, _| Ok(mass))?;
        }
    """}, errors=2),
    Case("persisted sentinel", {"src/lib.rs": """
        writer.produce_persisted::<Mesh>(job, key, |_, _| {
            Err(host::Error::NotExecuted { outcome: "miss" })
        })
    """}, errors=1),
    Case("captured snapshot", {"src/lib.rs": """
        writer.produce_persisted::<Mass>(job, key, move |r, _| {
            Ok(r.row(id)?.weight + snapshot.row(other)?.weight)
        })
    """}, advisories=1),
    Case("nested computation", {"src/lib.rs": """
        job.produce::<Total>(key, |r, _| r.produce::<Mass>(child, |c, _| Ok(c.row(id)?.weight)))
    """}),
    Case("pure input", {"src/lib.rs": """
        job.produce::<Area>(key, |_, _| Ok(width * height))
    """}),
]
