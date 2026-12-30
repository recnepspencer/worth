//! The author includes the subject. Only a Decode decision permits opening
//! the selected refusal's bytes. A reader can propagate an upstream refusal
//! but its own visibility cannot authorize that disclosure.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    #[must_use]
    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum RefusalReport<A, S> {
        Stopped(S),
        ReleaseUnavailable,
        Decode(A),
    }
}

verus_fn! {
    /// Decide the first refusal in publication order after checking the
    /// attempt's latch. With no upstream refusal the reader is the author.
    pub fn report_refusal<A: Copy, S: Copy, V: Fn(A) -> bool>(
        latched: Option<S>, observed: Option<S>, reader: A, upstream: Option<A>, visible: V,
    ) -> (report: RefusalReport<A, S>);
    requires {
        forall|a: A| visible.requires((a,)),
    }
    ensures {
        latched matches Some(stop) ==> report == RefusalReport::Stopped(stop),
        latched is None && observed is Some ==> report == RefusalReport::Stopped(observed->0),
        latched is None && observed is None ==> {
            let author = match upstream { Some(a) => a, None => reader };
            match report {
                RefusalReport::Stopped(_) => false,
                RefusalReport::Decode(a) => a == author && visible.ensures((author,), true),
                RefusalReport::ReleaseUnavailable => visible.ensures((author,), false),
            }
        },
    }
    body {
        if let Some(stop) = latched {
            return RefusalReport::Stopped(stop);
        }
        if let Some(stop) = observed {
            return RefusalReport::Stopped(stop);
        }
        let author = match upstream {
            Some(original) => original,
            None => reader,
        };
        if visible(author) {
            RefusalReport::Decode(author)
        } else {
            RefusalReport::ReleaseUnavailable
        }
    }
}
