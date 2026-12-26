use worth_query_decl::{Declares, Index, WorthIndex, WorthSettledRow};
use worth_query_host::{IndexProbe, PinnedSnapshot};

fn without_coverage<P, I>(pin: &PinnedSnapshot<P>, probe: &IndexProbe)
where
    P: Declares<Index, I>,
    I: WorthIndex<On: WorthSettledRow>,
{
    let _ = pin.probe::<I>(probe);
}

fn main() {}
