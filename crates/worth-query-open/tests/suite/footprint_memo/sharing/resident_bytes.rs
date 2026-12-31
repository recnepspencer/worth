use super::{config, reports, runs, AskOnce, Page, Render};
use std::io::Write;
use worth_query_open::MemoBudget;

#[test]
fn large_answers_evict_by_payload_bytes_and_keep_recent_small_answers() {
    let budget = MemoBudget::default().resident_bytes(41000);
    let (home, pin, _) = reports(config().memo_budget(budget));
    let meter = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
    };
    // Whether its recipe ran.
    let render = |tag, bytes| {
        let ask = || pin.once::<Render>(Page { bytes, tag }).unwrap();
        let (page, ran) = runs::<_, Render, _>(&home, &pin, ask);
        assert_eq!(page.as_bytes().len(), bytes as usize);
        ran > 0
    };
    assert!(render(1, 40000));
    let large = meter().answer_bytes;
    assert!(large >= 40000);
    assert!(render(2, 10));
    let charged = meter().answer_bytes;
    assert_eq!(charged, 2 * large - 39990);
    assert!(render(3, 40000));
    let stats = worth_query_ops::OpsHome::new(&home).memo_stats().unwrap();
    writeln!(
        std::io::stdout(),
        "payloads 40000+10+40000 resident={} evictions={}",
        stats.resident,
        stats.evictions
    )
    .unwrap();
    assert_eq!((stats.resident, stats.evictions), (2, 1));
    assert_eq!(meter().answer_bytes, charged);
    let before = meter().not_admitted;
    assert!(render(4, 65536));
    let after = meter();
    assert_eq!(
        (after.not_admitted, after.answer_bytes, after.staged),
        (before + 1, charged, 0)
    );
    assert!(!render(2, 10) && !render(3, 40000), "lost a resident");
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .evictions,
        1
    );
    writeln!(
        std::io::stdout(),
        "limit=41000 charged={charged} large={large} oversize rejected without eviction"
    )
    .unwrap();
}
