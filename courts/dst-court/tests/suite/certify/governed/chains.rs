//! A live name with one visible and one sealed predecessor. Only the
//! hidden twin subsequently merges another sealed row into this name.

use worth_query_decl::EntityRef;
use worth_query_host::{EntityName, Session};
use worth_query_ops::OpsReadExt;

use super::super::super::governed_home::{Chain, Gov, MergeHiddenChain, SeedChain};
use super::world::write;

pub(super) fn seed(admin: &Session<Gov>) -> (EntityRef<Chain>, EntityName) {
    let (child, visible, hidden) = admin
        .act_ephemeral(SeedChain {})
        .expect("the visible merge lands");
    let lineage = admin
        .pin()
        .expect("administrator pins")
        .lineage_of(child)
        .expect("lineage is readable")
        .expect("the merge minted a name");
    let mut parents = [visible, hidden];
    parents.sort_unstable();
    assert_eq!(lineage.parents, parents);
    (child, lineage.name)
}

pub(super) fn merge_hidden(admin: &Session<Gov>, (child, name): (EntityRef<Chain>, EntityName)) {
    write(
        admin,
        MergeHiddenChain {
            child,
            name_bytes: name.id().to_bytes(),
        },
    )
    .expect("a sealed peer merges into the live name");
}
