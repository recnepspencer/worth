//! Conservation at the two linearization points of a worker lease.
//! The CAS installs the first component only if the observed spare count
//! still holds. Its guard owns the second component until Drop returns it
//! by fetch_add. Atomicity and exactly one drop per guard are Rust obligations.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// A wave starts at its own item zero, even at a later input offset.
    #[derive(Clone, Copy)]
    pub(crate) enum Batch {
        Plain,
        Checked,
        Wave { offset: usize },
    }
}

verus_fn! {
    /// Only independent items may start sharing after an inline prefix.
    pub(crate) fn can_speculate_at(batch: Batch, index: usize) -> (allowed: bool);
    ensures {
        batch is Plain ==> allowed,
        batch is Checked ==> (allowed <==> index == 0),
        batch is Wave ==> (allowed <==> index == 0),
    }
    body {
        match batch {
            Batch::Plain => true,
            Batch::Checked | Batch::Wave { .. } => index == 0,
        }
    }
}

verus_fn! {
    /// New spare count and the number transferred to the guard.
    pub(crate) fn reserve(spare: usize, wanted: usize) -> (grant: (usize, usize));
    ensures {
        grant.1 == if wanted < spare { wanted } else { spare },
        grant.0 + grant.1 == spare,
    }
    body {
        let taken = if wanted < spare { wanted } else { spare };
        (spare - taken, taken)
    }
}

#[cfg(verus_keep_ghost)]
verus! {
    /// A successful CAS transfers exactly the grant proved by reserve.
    pub(crate) proof fn take_conserves(spare: usize, held: usize, grant: (usize, usize), capacity: usize)
        requires spare + held == capacity, grant.0 + grant.1 == spare,
        ensures
            held + grant.1 <= usize::MAX,
            grant.0 + (held + grant.1) == capacity,
    {}

    /// Other workers may have taken and returned permits since reservation.
    /// At drop, the outstanding total still includes this guard. Returning
    /// its grant cannot overflow or change the lease's capacity.
    pub(crate) proof fn release_conserves(spare: usize, held: usize, grant: usize, capacity: usize)
        requires spare + held == capacity, grant <= held,
        ensures
            spare + grant <= usize::MAX,
            (spare + grant) + (held - grant) == capacity,
            held == grant ==> spare + grant == capacity,
    {}
}
