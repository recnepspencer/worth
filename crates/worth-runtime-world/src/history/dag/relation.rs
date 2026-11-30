//! Ancestry over the whole history, and what makes a common ancestor maximal.

use super::RetainedHistory;
use vstd::prelude::*;

verus! {

/// Whether `parent` is either parent of `commit`.
pub open spec fn is_parent<H: RetainedHistory>(h: &H, commit: u64, parent: u64) -> bool {
    h.mainline(commit) == Some(parent) || h.source(commit) == Some(parent)
}

/// Every parent is older than its child: what a topological generation means.
pub open spec fn topological<H: RetainedHistory>(h: &H) -> bool {
    forall|commit: u64, parent: u64| #![trigger is_parent(h, commit, parent)]
        is_parent(h, commit, parent) ==> h.generation(parent) < h.generation(commit)
}

/// `ancestor` is `commit` or an ancestor of it.
pub open spec fn reaches<H: RetainedHistory>(h: &H, commit: u64, ancestor: u64) -> bool
    decreases h.generation(commit),
{
    commit == ancestor
    || (h.mainline(commit) matches Some(p)
        && h.generation(p) < h.generation(commit) && reaches(h, p, ancestor))
    || (h.source(commit) matches Some(p)
        && h.generation(p) < h.generation(commit) && reaches(h, p, ancestor))
}

pub open spec fn common<H: RetainedHistory>(h: &H, target: u64, source: u64, commit: u64) -> bool {
    reaches(h, target, commit) && reaches(h, source, commit)
}

/// Some other common ancestor descends from `commit`.
pub open spec fn below_common<H: RetainedHistory>(
    h: &H, target: u64, source: u64, commit: u64,
) -> bool {
    exists|above: u64| #![trigger reaches(h, above, commit)]
        common(h, target, source, above) && above != commit && reaches(h, above, commit)
}

/// The specification of a merge base:
/// `{ a in Anc(t) ∩ Anc(s) | no b in Anc(t) ∩ Anc(s) with a < b }`.
pub open spec fn maximal_common<H: RetainedHistory>(
    h: &H, target: u64, source: u64, commit: u64,
) -> bool {
    common(h, target, source, commit) && !below_common(h, target, source, commit)
}

/// An ancestor is strictly older, unless it is the commit itself.
pub proof fn lemma_reaches_is_older<H: RetainedHistory>(h: &H, commit: u64, ancestor: u64)
    requires reaches(h, commit, ancestor),
    ensures
        commit == ancestor || h.generation(ancestor) < h.generation(commit),
    decreases h.generation(commit),
{
    if commit != ancestor {
        if let Some(p) = h.mainline(commit) {
            if h.generation(p) < h.generation(commit) && reaches(h, p, ancestor) {
                lemma_reaches_is_older(h, p, ancestor);
            }
        }
        if let Some(p) = h.source(commit) {
            if h.generation(p) < h.generation(commit) && reaches(h, p, ancestor) {
                lemma_reaches_is_older(h, p, ancestor);
            }
        }
    }
}

pub proof fn lemma_reaches_transitive<H: RetainedHistory>(h: &H, a: u64, b: u64, c: u64)
    requires reaches(h, a, b), reaches(h, b, c),
    ensures reaches(h, a, c),
    decreases h.generation(a),
{
    if a != b {
        if let Some(p) = h.mainline(a) {
            if h.generation(p) < h.generation(a) && reaches(h, p, b) {
                lemma_reaches_transitive(h, p, b, c);
            }
        }
        if let Some(p) = h.source(a) {
            if h.generation(p) < h.generation(a) && reaches(h, p, b) {
                lemma_reaches_transitive(h, p, b, c);
            }
        }
    }
}

/// One parent edge is one step of ancestry.
pub proof fn lemma_parent_reaches<H: RetainedHistory>(h: &H, commit: u64, parent: u64)
    requires topological(h), is_parent(h, commit, parent),
    ensures
        reaches(h, commit, parent),
        h.generation(parent) < h.generation(commit),
{
    assert(reaches(h, parent, parent));
}

/// An ancestor other than the commit itself lies behind one of its parents.
pub proof fn lemma_reaches_through_parent<H: RetainedHistory>(
    h: &H, commit: u64, ancestor: u64,
) -> (parent: u64)
    requires reaches(h, commit, ancestor), commit != ancestor,
    ensures is_parent(h, commit, parent), reaches(h, parent, ancestor),
{
    if h.mainline(commit) matches Some(p)
        && h.generation(p) < h.generation(commit) && reaches(h, p, ancestor) {
        h.mainline(commit).unwrap()
    } else {
        h.source(commit).unwrap()
    }
}

/// Where two commits have a common ancestor they have a maximal one.
pub proof fn lemma_maximal_exists<H: RetainedHistory>(
    h: &H, target: u64, source: u64, commit: u64,
) -> (maximal: u64)
    requires common(h, target, source, commit),
    ensures maximal_common(h, target, source, maximal),
    decreases h.generation(target) - h.generation(commit),
{
    if below_common(h, target, source, commit) {
        let above = choose|above: u64| #![trigger reaches(h, above, commit)]
            common(h, target, source, above) && above != commit && reaches(h, above, commit);
        lemma_reaches_is_older(h, above, commit);
        lemma_reaches_is_older(h, target, above);
        lemma_maximal_exists(h, target, source, above)
    } else {
        commit
    }
}

}
