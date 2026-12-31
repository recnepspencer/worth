use worth_query_decl::lowering::{Declares, Index, WorthIndex, WorthSettledRow};
use worth_query_host::PinnedSnapshot;

fn without_coverage<P, I>(pin: &PinnedSnapshot<P>, probe: I::Probe)
where
    P: Declares<Index, I>,
    I: WorthIndex<On: WorthSettledRow>,
{
    let _ = pin.probe::<I>(probe);
}

fn main() {}

use worth_query_host::SnapshotRead;
