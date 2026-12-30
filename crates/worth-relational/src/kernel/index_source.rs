//! A managed index reads either its own aspect or the ordered inputs of
//! its fixed projection. A preview need never have stored that projection.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    pub(crate) enum IndexSource<'a, A> {
        Direct(A),
        Fixed(&'a [A]),
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    // Tokens stand for whole postings. The field reader and fixed producer
    // are arbitrary, so this also covers a missing or stale stored cell.
    pub(crate) open spec fn image<A>(
        source: IndexSource<A>,
        stored: spec_fn(A) -> Option<int>,
        project: spec_fn(Seq<A>) -> Option<int>,
    ) -> Option<int> {
        match source {
            IndexSource::Direct(id) => stored(id),
            IndexSource::Fixed(inputs) => project(inputs@),
        }
    }
}

verus_fn! {
    pub(crate) fn index_source<A: Copy>(aspect: A, inputs: &[A]) -> (source: IndexSource<'_, A>);
    ensures {
        forall |stored: spec_fn(A) -> Option<int>, project: spec_fn(Seq<A>) -> Option<int>|
            #[trigger] image(source, stored, project) ==
                if inputs@.len() == 0 { stored(aspect) } else { project(inputs@) },
    }
    body {
        if inputs.is_empty() {
            IndexSource::Direct(aspect)
        } else {
            IndexSource::Fixed(inputs)
        }
    }
}
