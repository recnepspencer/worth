from worth_app_guard.cases import Case

CASES = [
    Case("precomputed answer", {"src/lib.rs": """
        builder.recipe::<Mass>(move |_, _| Ok(mass))
    """}, errors=1),
    Case("miss sentinel", {"src/lib.rs": """
        builder.recipe::<Mesh>(|_, _| {
            Err(host::Error::NotExecuted { outcome: "miss" })
        })
    """}, errors=1),
    Case("captured snapshot", {"src/lib.rs": """
        builder.recipe::<Mass>(move |r, &id| {
            Ok(r.row(id)?.weight + snapshot.row(other)?.weight)
        })
    """}, advisories=1),
    Case("nested computation", {"src/lib.rs": """
        builder.recipe::<Total>(|r, child| r.ask::<Mass>(child))
    """}),
    Case("pure input", {"src/lib.rs": """
        builder.recipe::<Area>(|_, area| Ok(area.width * area.height))
    """}),
    Case("question as output", {"src/lib.rs": """
        builder.recipe::<Scale>(|_, &scale| Ok(scale))
    """}),
]
