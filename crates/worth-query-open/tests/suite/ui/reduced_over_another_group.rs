mod draft_group_read;
use draft_group_read::*;
use worth_query_host::SnapshotRead;
#[derive(worth_query_decl::WorthGroup)]
#[worth(name="bank.by_amount",groups(Allocation by (Allocation::AMOUNT)))]
struct Other;
fn wrong(pin:&worth_query_host::PinnedSnapshot<Bank>,owner:worth_query_decl::EntityRef<Account>){
    let _ = pin.reduction::<ByPocket>(&worth_query_decl::lowering::GroupRef::<Other>::new(owner,(7,)));
}
fn main() {}
