use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, SecretField,
    WorthAbilities, WorthSchema,
};
use worth_query_host::PinnedSnapshot;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "whole.abilities")]
pub enum Audit {
    Read,
}

#[derive(WorthSchema)]
#[worth(entity = "whole.open")]
pub struct Open {
    pub name: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "whole.priced")]
pub struct Priced {
    pub name: BoundedString<8>,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "whole.audited")]
pub struct Audited {
    #[worth(capability = Audit::Read)]
    pub note: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "whole.vault")]
pub struct Vault {
    pub pin: SecretField<u32>,
}

worth_program! {
    pub struct Shop;
    name: "whole.shop",
    entities: [Open, Priced, Audited, Vault],
    abilities: [Audit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(snapshot: &PinnedSnapshot<Shop>, id: EntityRef<Open>) {
    let _ = snapshot.get_row(id);
}

fn priced(snapshot: &PinnedSnapshot<Shop>, id: EntityRef<Priced>) {
    let _ = snapshot.get_row(id);
}

fn audited(snapshot: &PinnedSnapshot<Shop>, id: EntityRef<Audited>) {
    let _ = snapshot.row(id);
}

fn vault(snapshot: &PinnedSnapshot<Shop>, id: EntityRef<Vault>) {
    let _ = snapshot.row(id);
}

fn main() {}

use worth_query_host::SnapshotRead;
