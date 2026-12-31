mod parts;
use parts::{App, Body, Edit, Model};
use worth_query_decl::EntityRef;
use worth_query_host::{Draft, OfEntity};
use worth_query_ops::{EffectIntent, NamingBatch, OpsDraftExt, Temporal};

fn attempt(
    parent: &mut Draft<'_, App, Edit>,
    id: EntityRef<Body>,
    effect: EffectIntent,
    names: &NamingBatch<OfEntity>,
    when: Temporal,
) {
    let mut draft = parent.part::<Model>();
    let _ = draft.send_effect(effect);
    let _ = draft.name_entity(id, "other.names", b"birth");
    let _ = draft.rename(names);
    let _ = draft.spend_nonce("app", b"nonce");
    let _ = draft.schedule::<Edit>(b"app", when);
    let _ = draft.unschedule(b"app");
    let _ = draft.release_lease(draft.principal(), 1);
}

fn main() {}
