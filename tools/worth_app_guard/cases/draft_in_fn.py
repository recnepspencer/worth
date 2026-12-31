from worth_app_guard.cases import Case

CASES = [
    Case(
        "Draft inside impl FnMut parameter",
        {
            "src/lib.rs": """
                pub fn run_with<P, A>(f: impl FnMut(&mut Draft<P, A>) -> Result<(), Error>) {}
            """
        },
        advisories=1,
    ),
    Case(
        "renamed Draft inside dyn FnOnce type",
        {
            "src/lib.rs": """
                use worth_query_host::Draft as TxDraft;
                pub fn deferred(f: Box<dyn FnOnce(&mut TxDraft<App, Edit>)>) {}
            """
        },
        advisories=1,
    ),
    Case(
        "concrete helper taking &mut Draft directly",
        {
            "src/lib.rs": """
                pub fn write_order(d: &mut Draft<App, OpenOrder>) -> Result<(), Error> {
                    Ok(())
                }
            """
        },
    ),
    Case(
        "FnMut without Draft is clean",
        {
            "src/lib.rs": """
                pub fn map_items(f: impl FnMut(u64) -> u64) -> u64 { f(1) }
            """
        },
    ),
]
