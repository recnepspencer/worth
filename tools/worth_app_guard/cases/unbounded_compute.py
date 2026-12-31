from worth_app_guard.cases import Case

CASES = [
    Case("recipe asks meter the computation", {"src/lib.rs": (
        "fn run() { s.compute_job(budget, token)?.run(|job| job.ask::<Recipe>(&q))?;"
        "s.compute_job(budget, token)?.run(|job| job.ask(&q))?; }")}),
    Case("unbounded budgets and uncancellable tokens", {"src/lib.rs": (
        "use worth_query_host::{CancellationToken, ExecutionBudget};\n"
        "use worth_query_host::CancellationToken as Ct;\n"
        "fn f() {\n"
        "    let _ = ExecutionBudget::new(None, None);\n"
        "    let _ = ExecutionBudget::UNLIMITED;\n"
        "    let _ = worth_query_host::ExecutionBudget::default();\n"
        "    let _ = CancellationToken::never();\n"
        "    let _ = Ct::default();\n}\n")}, errors=5),
    Case("compute_job runs that never meter, chained and bound", {"src/lib.rs": (
        "fn f(session: &S) -> R {\n"
        "    session.compute_job(\"a\", budget())?.run(|ctx| Ok(ctx.snapshot().len()))?;\n"
        "    let job = session\n        .compute_job(\"b\", budget())?;\n"
        "    job.run(move |_ctx| { total() })?;\n"
        "    job.run(unmetered)\n}\n"
        "fn unmetered(ctx: &mut C) -> R { Ok(1) }\n")}, errors=3),
    Case("bounded budgets and metered jobs", {"src/lib.rs": (
        "fn f(session: &S, token: CancellationToken) -> R {\n"
        "    let budget = ExecutionBudget::new(Some(1_000), None);\n"
        "    let job = session.compute_job(\"a\", budget)?;\n"
        "    job.run(|ctx| { ctx.charge(10, 0)?; Ok(1) })?;\n"
        "    job.run(|ctx| ctx.work().map_ordered(items(), step))?;\n"
        "    session.compute_job(\"b\", budget)?.run(|ctx| walk(ctx))\n}\n"
        "fn walk(ctx: &mut C) -> R { ctx.check_stop()?; Ok(2) }\n")}),
    Case("tests, comments and strings are not scanned", {"src/lib.rs": (
        "// ExecutionBudget::UNLIMITED and CancellationToken::never()\n"
        "const S: &str = \"ExecutionBudget::new(None, None)\";\n"
        "#[cfg(test)]\nmod tests {\n    fn t(s: &S) { let _ = CancellationToken::never();\n"
        "        s.compute_job(\"t\", ExecutionBudget::UNLIMITED).run(|c| Ok(1)); }\n}\n")}),
    Case("each job binding is judged in its own block, once", {"src/lib.rs": (
        "fn a(s: &S) -> R {\n    let job = s.compute_job(\"a\", budget())?;\n    job.run(|c| Ok(1))\n}\n"
        "fn b(s: &S) -> R {\n    let job = s.compute_job(\"b\", budget())?;\n    job.run(|c| Ok(2))\n}\n")}, errors=2),
    Case("a metered job leaves later same-named bindings alone", {"src/lib.rs": (
        "fn a(s: &S) -> R {\n    let job = s.compute_job(\"a\", budget())?;\n    job.run(|c| c.charge(1, 0))?;\n"
        "    let job = Other::new();\n    job.run(|| 41)\n}\n"
        "fn b(job: &Other) -> u32 { job.run(|| 42) }\n")}),
    Case("an inner-block rebinding shadows the job only inside that block", {"src/lib.rs": (
        "fn a(s: &S) -> R {\n    let job = s.compute_job(\"a\", budget())?;\n"
        "    {\n        let job = Other::new();\n        job.run(|| 1);\n    }\n"
        "    job.run(|c| Ok(2))\n}\n")}, errors=1),
]
