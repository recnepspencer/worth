//! The parent fits the reading budget, but its child's evidence does not.
use super::*;

#[test]
fn an_oversized_child_is_recalled_locally_and_keeps_its_parent_out_of_storage() {
    let disk = RamDisk::new();
    let open = || {
        let budget = MemoBudget::default().reading_units(40).unwrap();
        Home::<Cad>::builder(RamMedia::new(&disk), config().memo_budget(budget))
            .recipe::<PartCount>(async |mut ctx: RecipeContext<'_, Cad>, q: Price| {
                if q.depth == 0 {
                    let mut count = 0;
                    for row in q.choices {
                        count +=
                            u64::from(ctx.row_dynamic(EntityRef::<Part>::new(row)?)?.is_some());
                    }
                    return Ok(Answered(count));
                }
                let child = Price { depth: 0, ..q };
                let first = ctx.ask::<PartCount>(child.clone()).await?;
                let second = ctx.ask::<PartCount>(child).await?;
                assert_eq!(first, second);
                Ok(second)
            })
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let reader = principal(&home, "editor", OWNER);
    let ids = parts(&home.session(reader).unwrap(), 48);
    let question = Price {
        choices: ids.iter().map(|p| p.id()).collect(),
        ..price(ids[0], 1)
    };
    let check = |home: &Home<Cad>| {
        let pin = home.session(reader).unwrap().pin().unwrap();
        let before = home.diagnostics().reading_stats();
        let misses = home.memo_stats().unwrap().misses;
        assert_eq!(
            home.ask_persisted::<PartCount>(&pin, question.clone())
                .unwrap(),
            Answered(48)
        );
        let stats = home.diagnostics().reading_stats();
        // Only the leaf overflows. The two ordered asks both fit the parent.
        assert_eq!(stats.not_admitted - before.not_admitted, 1);
        assert_eq!(home.memo_stats().unwrap().misses - misses, 2);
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
