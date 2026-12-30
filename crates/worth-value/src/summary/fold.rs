//! A declaration and its driver share these laws without a dependency
//! between the relational spine and the query declaration facade.
use super::WorthSummary;

/// The types supplied by a fold declaration.
// v2-guard: law-trait
pub trait FoldTypes: 'static {
    type Node;
    type Edge;
    type Summary: WorthSummary;
}

/// A deterministic local contribution and a transform per incoming line.
/// A shared child contributes along every path. Only interpreting a fold
/// as an exploded list requires the transform to distribute over combine.
// v2-guard: law-trait
pub trait FoldLaw: FoldTypes {
    fn node(row: Self::Node) -> Self::Summary;

    fn edge(_line: Self::Edge, child: &Self::Summary) -> Self::Summary {
        child.clone()
    }
}

/// One declaration cannot both release a summary and report hidden targets.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FoldMode {
    /// Follow visible targets, refusing withheld fields.
    #[default]
    Default,
    /// Also disclose the single bit that at least one target is hidden.
    WithheldTargets { reason: &'static str },
    /// Include protected inputs. Release only the bounded summary.
    Releases { reason: &'static str },
}

/// The declaration owns this policy. A reader cannot change it per call.
// v2-guard: law-trait
pub trait FoldDisclosure: FoldLaw {
    const MODE: FoldMode = FoldMode::Default;
}
