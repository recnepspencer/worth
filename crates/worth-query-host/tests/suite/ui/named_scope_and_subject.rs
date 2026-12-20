use worth_query_decl::{EntityRef, Violation, WorthSchema};
use worth_query_host::ScopeKey;

#[derive(WorthSchema)]
#[worth(entity = "catalog.part")]
pub struct Part {
    pub complete: bool,
}

fn main() {
    let id = b"42";
    let _ = ScopeKey::DEFAULT;
    let _ = ScopeKey::named("commercial");
    let scope = ScopeKey::derived("vendor", id);
    let part_ref = EntityRef::<Part>::keyed(scope, id);
    let _ = Violation::with_subject("incomplete", part_ref);
}
