use super::*;

#[test]
fn independent_query_and_live_limits_use_the_configured_retry_window() {
    use worth_query_host::{DeliveryPolicy, ExecutionProfile, ExecutionStop};
    for limit_live in [true, false] {
        let time = clock();
        let tiny = super::super::fixture::budget(u64::MAX, 1);
        let config = super::super::fixture::config_at(time.clone())
            .execution(ExecutionProfile {
                queries: (!limit_live).then_some(tiny),
                live_evaluations: limit_live.then_some(tiny),
                ..Default::default()
            })
            .delivery(DeliveryPolicy {
                live_retry_initial: span(7000),
                live_retry_cap: span(9000),
                ..Default::default()
            });
        let home = open_on(RamMedia::new(&RamDisk::new()), config);
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        insert(&editor, "part", 1);
        let query = editor.pin().unwrap().query(PartsByName);
        let mut page = live(&editor, Pace::immediate());
        if limit_live {
            assert!(query.is_ok());
            for delay in [7000, 9000] {
                assert_eq!(
                    page.try_poll().unwrap_err().interruption(),
                    Some(Stop::Execution(ExecutionStop::BudgetExceeded))
                );
                time.advance(Duration::from_micros(delay - 1)).unwrap();
                assert_eq!(page.poll(), Seen::Pending);
                time.advance(Duration::from_micros(1)).unwrap();
            }
            assert_eq!(
                page.try_poll().unwrap_err().interruption(),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
        } else {
            assert_eq!(
                query.err().and_then(|e| e.interruption()),
                Some(Stop::Execution(ExecutionStop::BudgetExceeded))
            );
            assert_eq!(page.poll(), Seen::Rows(1));
        }
    }
}
