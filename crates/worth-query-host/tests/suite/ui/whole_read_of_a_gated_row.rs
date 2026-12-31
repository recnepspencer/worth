use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, SecretField, WorthAbilities, WorthEntity};
use worth_query_decl::lowering::{WorthAbilities, WorthEntity};
use worth_query_host::PinnedSnapshot;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "whole.abilities")]
pub enum Audit {
    Read,
}

#[derive(WorthEntity)]
#[worth(name = "whole.open")]
pub struct Open {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "whole.priced")]
pub struct Priced {
    pub name: BoundedString<8>,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthEntity)]
#[worth(name = "whole.audited")]
pub struct Audited {
    #[worth(capability = Audit::Read)]
    pub note: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "whole.vault")]
pub struct Vault {
    pub pin: SecretField<u32>,
}

worth_program! {
    pub struct Shop;
    name: "whole.shop",

    
    declare: [Open, Priced, Audited, Vault, Audit],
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
