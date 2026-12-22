//! A memo row retires only as it was judged: whatever saves it again in the
//! meantime keeps it.

use worth_home::Home;
use worth_id::{EntityId, SchemaAspectId};
use worth_relational::{MemoStanding, MemoSweepLimits};
use worth_value::Value;

use super::fixture::{home, principal};

const OUTPUT: SchemaAspectId = SchemaAspectId::new(1);
const LIMITS: MemoSweepLimits = MemoSweepLimits::new(8, 0);

fn save(home: &Home, slot: EntityId, output: i64) {
    home.memo_put(slot, OUTPUT, Some(vec![Value::Int(output)]))
        .unwrap();
}

#[test]
fn a_row_saved_again_after_it_was_judged_outlives_the_retirement() {
    let home = home();
    let (kept, retired) = (principal(1), principal(2));
    save(&home, kept, 1);
    save(&home, retired, 2);
    let (rows, step) = home
        .retire_memos(None, LIMITS, u64::MAX, |row| {
            if row.field(0) == Some(&Value::Int(1)) {
                save(&home, kept, 10);
            }
            MemoStanding::Superseded
        })
        .unwrap();
    assert_eq!((rows, step.examined()), (1, 2));
    let held = |slot| home.memo(slot, OUTPUT).unwrap();
    assert_eq!(held(kept), Some(vec![Value::Int(10)]));
    assert_eq!(held(retired), None);
}
