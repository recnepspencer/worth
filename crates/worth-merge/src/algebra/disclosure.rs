//! What a caller may be shown, decided from what the caller asks for and holds.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus_items! {
    /// Whether a caller is shown what it asks for.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Disclosure {
        Admitted,
        Insufficient,
    }
}

merge_loop_fn! {
    /// Whether a declared scope names a subject.
    pub fn discloses(declared: &Vec<u64>, subject: u64) -> (discloses: bool);
    ensures { discloses == declared@.contains(subject), }
    init { let mut index: usize = 0; }
    while (index < declared.len() && declared.get(index) != Some(&subject))
    invariant {
        index <= declared@.len(),
        forall|i: int| 0 <= i < index ==> declared@[i] != subject,
    }
    decreases { declared@.len() - index }
    step { index += 1; }
    after {
        let discloses = index < declared.len();
        verified! { if discloses { assert(declared@[index as int] == subject); } }
        discloses
    }
}

merge_loop_fn! {
    /// Admit a declared scope the caller's grant covers whole.
    ///
    /// The answer is a function of the two scopes. It reads no record, so it is
    /// the same in every world the caller cannot tell apart.
    ///
    /// Complexity: O(declared * granted), both fixed by the program.
    pub fn check_predeclared(declared: &Vec<u64>, granted: &Vec<u64>) -> (admitted: Disclosure);
    ensures {
        admitted == Disclosure::Admitted <==> forall|i: int| #![trigger declared@[i]]
            0 <= i < declared@.len() ==> granted@.contains(declared@[i]),
    }
    init { let mut index: usize = 0; }
    while (index < declared.len() && match declared.get(index) {
        Some(&subject) => discloses(granted, subject),
        None => false,
    })
    invariant {
        index <= declared@.len(),
        forall|i: int| #![trigger declared@[i]] 0 <= i < index ==>
            granted@.contains(declared@[i]),
    }
    decreases { declared@.len() - index }
    step { index += 1; }
    after {
        if index < declared.len() {
            verified! { assert(!granted@.contains(declared@[index as int])); }
            Disclosure::Insufficient
        } else {
            Disclosure::Admitted
        }
    }
}

verus_items! {
    /// What a decided comparison answers its caller.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum VisibleAnswer {
        /// There is nothing to do, as far as the caller is shown.
        AlreadyCurrent,
        Decided,
    }
}

merge_fn! {
    /// Classify a comparison by what it reports.
    ///
    /// `unchanged` is whether the commits compared changed nothing shown. To a
    /// caller shown part of the product, commits that report nothing are no
    /// commits: whether there were any is not theirs to learn.
    pub fn classify_visible(whole: bool, unchanged: bool, reported: usize)
        -> (answer: VisibleAnswer);
    ensures {
        answer == VisibleAnswer::AlreadyCurrent <==> unchanged || (!whole && reported == 0),
    }
    body {
        if unchanged || (!whole && reported == 0) {
            VisibleAnswer::AlreadyCurrent
        } else {
            VisibleAnswer::Decided
        }
    }
}
