
The pin requires a field of the subject's entity, not a field of a
related entity, even when both fields have the same value type.

```compile_fail,E0308
use worth_query_decl::lowering::{Declares, Entity};
use worth_query_decl::{EntityRef, WorthEntity};
use worth_query_host::PinnedSnapshot;
use worth_query_ops::{CausalBudget, PinnedSnapshotOpsExt};
#[derive(WorthEntity)]
#[worth(name = "trace.row")]
pub struct Row { pub x: i64 }
#[derive(WorthEntity)]
#[worth(name = "trace.detail")]
pub struct Detail { pub hidden: i64 }
fn inspect<P: Declares<Entity, Row>>(pin: &PinnedSnapshot<P>, id: EntityRef<Row>, budget: CausalBudget) {
    let _ = pin.impact(id, Row::X, budget);
    let _ = pin.impact(id, Detail::HIDDEN, budget);
}
```
