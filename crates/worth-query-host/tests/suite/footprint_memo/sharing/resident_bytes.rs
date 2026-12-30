use super::{config, principal, Payload, Reading, Render, Reports, EDITOR};
use crate::suite::one_job::DemandOnce;
use std::io::Write;
use worth_query_host::{Home, MemoBudget, RamDisk, RamMedia};

#[test]
fn large_answers_evict_by_payload_bytes_and_keep_recent_small_answers() {
    let budget = MemoBudget::default().resident_bytes(41000);
    let home = Home::<Reports>::open(RamMedia::new(&RamDisk::new()), config().memo_budget(budget))
        .unwrap()
        .0;
    let pin = home
        .session(principal(&home, "reporter", EDITOR))
        .unwrap()
        .pin()
        .unwrap();
    let meter = || home.diagnostics().reading_stats();
    let render = |key: &[u8], len| {
        let result = pin
            .ask_once::<Render>(Reading::whole_tables(key), |_, _| {
                Ok(Payload::new(vec![42; len])?)
            })
            .unwrap();
        assert_eq!(result.as_bytes(), vec![42; len]);
    };
    render(b"first", 40000);
    let large = meter().answer_bytes;
    assert!(large >= 40000);
    render(b"small", 10);
    let charged = meter().answer_bytes;
    assert_eq!(charged, 2 * large - 39990);
    render(b"second", 40000);
    let stats = home.memo_stats().unwrap();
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
    render(b"oversize", 65536);
    let after = meter();
    assert_eq!(
        (after.not_admitted, after.answer_bytes, after.staged),
        (before + 1, charged, 0)
    );
    for key in [b"small".as_slice(), b"second"] {
        pin.ask_once::<Render>(Reading::whole_tables(key), |_, _| panic!("lost resident"))
            .unwrap();
    }
    assert_eq!(home.memo_stats().unwrap().evictions, 1);
    writeln!(
        std::io::stdout(),
        "limit=41000 charged={charged} large={large} oversize rejected without eviction"
    )
    .unwrap();
}
