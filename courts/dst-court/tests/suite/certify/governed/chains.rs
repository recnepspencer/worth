//! A live name with one visible and one sealed predecessor. Only the
//! hidden twin subsequently merges another sealed row into this name.

use worth_query_decl::EntityRef;
use worth_query_host::{EntityName, Session};
use worth_query_open::MergePosture;
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::{NameInput, NamingBatch};

use super::super::super::governed_home::{Chain, Gov, READONLY, SEALED};
use super::world::write;

fn chain(input: i64) -> Chain {
    Chain {
        input,
        middle: 0,
        output: 0,
    }
}

pub(super) fn seed(admin: &Session<Gov>) -> (EntityRef<Chain>, EntityName) {
    let (child, visible, hidden) = write(admin, |w| {
        let parent = w.in_scope(READONLY).insert(chain(1))?;
        let peer = w.in_scope(SEALED).insert(chain(0))?;
        let child = w.in_scope(READONLY).insert(chain(2))?;
        let (visible, _) = w.name_entity(parent, "gov.names", b"origin")?;
        let (hidden, _) = w.name_entity(peer, "gov.names", b"sealed")?;
        let mut names = NamingBatch::new();
        names.merge(
            &[NameInput::Existing(visible), NameInput::Existing(hidden)],
            MergePosture::MintNew,
            child.id(),
        );
        w.rename(&names)?;
        Ok((child, visible, hidden))
    })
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
    write(admin, |w| {
        let hidden = w.in_scope(SEALED).insert(chain(3))?;
        let (peer, _) = w.name_entity(hidden, "gov.names", b"another")?;
        let mut names = NamingBatch::new();
        names.merge(
            &[NameInput::Existing(name), NameInput::Existing(peer)],
            MergePosture::KeepParent(NameInput::Existing(name)),
            child.id(),
        );
        w.rename(&names)?;
        Ok(())
    })
    .expect("a sealed peer merges into the live name");
}
