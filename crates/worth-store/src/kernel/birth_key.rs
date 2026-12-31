//! Admit a writer key only when at least one byte is nonzero.
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_loop_fn! {
    pub(crate) fn nonzero_birth_key(key: &[u8]) -> (valid: bool);
    ensures {
        valid <==> exists|i: int| 0 <= i < key.len() && key[i] != 0,
    }
    init {
        let mut index = 0usize;
        let mut valid = false;
    }
    while (index < key.len())
    invariant {
        index <= key.len(),
        valid <==> exists|i: int| 0 <= i < index && key[i] != 0,
    }
    decreases { key.len() - index, }
    step {
        valid |= key.get(index).copied().unwrap_or(0) != 0;
        index += 1;
    }
    after {
        valid
    }
}
