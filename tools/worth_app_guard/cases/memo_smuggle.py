from worth_app_guard.cases import Case

CASES = [
    Case("probe then put", {"src/lib.rs": """
        let probe = pin.produce::<Mass>(key, |_| Err(Error::NotExecuted { outcome: "probe" }));
        if probe.is_err() {
            let mass = compute(&pin)?;
            pin.produce::<Mass>(key, |_| Ok(mass))?;
        }
    """}, errors=2),
    Case("persisted sentinel", {"src/lib.rs": """
        writer.produce_persisted::<Mesh>(&pin, key, |_| {
            Err(host::Error::NotExecuted { outcome: "miss" })
        })
    """}, errors=1),
    Case("captured snapshot", {"src/lib.rs": """
        writer.produce_persisted::<Mass>(&snapshot, key, move |r| {
            Ok(r.row(id)?.weight + snapshot.row(other)?.weight)
        })
    """}, advisories=1),
    Case("nested computation", {"src/lib.rs": """
        pin.produce::<Total>(key, |r| r.produce::<Mass, _, _>(child, |c| Ok(c.row(id)?.weight)))
    """}),
    Case("pure input", {"src/lib.rs": """
        pin.produce::<Area>(key, |_| Ok(width * height))
    """}),
]
