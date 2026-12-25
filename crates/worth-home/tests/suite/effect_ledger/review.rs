use super::*;
#[test]
fn delivery_between_inspect_and_land_defeats_exact_revert() {
    use super::super::reviewed_revert::{self as reviewed, WHO};
    for deliver in [false, true] {
        let home = open(&RamDisk::new(), reviewed::schema(), &clock());
        let row = reviewed::seed(&home);
        let receipt = home
            .act(MAIN, |tx| {
                tx.enqueue_effect(intent(1));
                tx.put(row, LABEL, vec![worth_value::Value::Int(3)])
            })
            .unwrap()
            .1;
        let selected = receipt.commit().unwrap();
        let shown = home
            .review_revert(MAIN, selected, WHO.into())
            .unwrap()
            .inspect(&home, None)
            .unwrap();
        if deliver {
            home.drive_effects(&provider(DriverOutcome::Completed), 1)
                .unwrap();
        }
        let before = home.last_lsn();
        let reply = home.land_revert(MAIN, WHO.into(), shown);
        if deliver {
            assert!(
                matches!(reply,Err(Error::ExternalEffectCannotRewind{commit,effect}) if commit==selected && effect==receipt.effects()[0])
            );
            assert_eq!(home.last_lsn(), before);
        } else {
            assert!(reply.unwrap().changed());
        }
    }
}
