
The pin requires a field of the subject's entity, not a field of a
related entity, even when both fields have the same value type.

```compile_fail,E0308
use worth_query_decl::{Declares, Entity, EntityRef, WorthSchema};
use worth_query_host::{CausalBudget, PinnedSnapshot};
#[derive(WorthSchema)]
#[worth(entity = "trace.row")]
pub struct Row { pub x: i64 }
#[derive(WorthSchema)]
#[worth(entity = "trace.detail")]
pub struct Detail { pub hidden: i64 }
fn inspect<P: Declares<Entity, Row>>(pin: &PinnedSnapshot<P>, id: EntityRef<Row>, budget: CausalBudget) {
    let _ = pin.impact(id, Row::X, budget);
    let _ = pin.impact(id, Detail::HIDDEN, budget);
}
```
