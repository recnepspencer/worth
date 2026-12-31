//! The parent fits the reading budget, but its child's evidence does not.
use super::*;

#[test]
fn an_oversized_child_is_recalled_locally_and_keeps_its_parent_out_of_storage() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let open = || {
        let budget = MemoBudget::default().reading_units(40).unwrap();
        ran.open(&disk, config().memo_budget(budget))
    };
    let home = open();
    let who = principal(&home, "editor", OWNER);
    let ids = goods(&home.session(who).unwrap(), 48);
    let asked = Quoting::Twice(packed(&Quoting::Present(ids)));
    let check = |home: &Home<Tariff>| {
        let pin = home.session(who).unwrap().pin().unwrap();
        let before = worth_query_ops::OpsHome::new(home)
            .diagnostics()
            .reading_stats();
        let misses = worth_query_ops::OpsHome::new(home)
            .memo_stats()
            .unwrap()
            .misses;
        ran.take();
        let saved = home.persist::<Quote>(&pin, &asked).unwrap();
        assert_eq!(saved, Answered(48));
        assert_eq!(ran.take().len(), 2, "asked twice, answered by one run");
        let stats = worth_query_ops::OpsHome::new(home)
            .diagnostics()
            .reading_stats();
        // Only the leaf overflows. The two ordered asks both fit the parent.
        assert_eq!(stats.not_admitted - before.not_admitted, 1);
        assert_eq!(
            worth_query_ops::OpsHome::new(home)
                .memo_stats()
                .unwrap()
                .misses
                - misses,
            2
        );
        assert_eq!(
            (stats.admitted, stats.staged, stats.answer_bytes),
            (0, 0, 0)
        );
    };
    check(&home);
    check(&home);
    home.close().unwrap();
    drop(home);
    check(&open());
}
