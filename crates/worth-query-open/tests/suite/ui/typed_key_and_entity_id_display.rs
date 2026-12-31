//! Raw `&[u8]` keys on `insert_keyed`, `insert_child`, `get_child`, and
//! `EntityRef::keyed` fail to compile, and `EntityId` has no `Display` impl.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy, ScopeKey,
    WorthEntity, WorthKey,
};
use worth_query_host::{Draft, Error, PinnedSnapshot};
use worth_query_ops::OpsReadExt;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "key.code", version = 1, life = owner)]
pub struct CodeKey(pub BoundedString<32>);

#[derive(WorthEntity)]
#[worth(name = "key.parent", keyed = CodeKey)]
pub struct Parent {
    pub label: u64,
}

#[derive(WorthEntity)]
#[worth(name = "key.child", disclosed_with = Parent, via = parent, keyed = CodeKey)]
pub struct Child {
    pub parent: EntityRef<Parent>,
    pub value: u64,
}

#[worth_query_host::action(name = "key.write", writes(Parent, Child))]
pub fn write(d: &mut Draft<'_, App, Write>, parent: EntityRef<Parent>) -> Result<(), Error> {
    let _ = d.insert_keyed(b"raw", Parent { label: 1 })?;
    let _ = d.insert_child(parent, b"raw", Child { parent, value: 2 })?;
    Ok(())
}

worth_program! {
    pub struct App;
    name: "key.app",
    declare: [Parent, Child, Write],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn raw_keys_and_display(pin: &PinnedSnapshot<App>, parent: EntityRef<Parent>, id: EntityId) {
    let _ = EntityRef::<Parent>::keyed(ScopeKey::DEFAULT, b"raw");
    let _ = pin.get_child::<Child>(parent, b"raw");
    let _ = id.to_string();
    let _ = format!("{id}");
}

fn main() {}
