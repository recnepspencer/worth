/// Where an admitted query read takes its basis from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationQueryBasisPosture {
    /// The basis selected on the product branch at admission.
    SelectedProduct,
}

/// The consistency an admitted query read guarantees.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationQueryConsistency {
    /// Every row comes from the one product-branch snapshot selected at admission.
    SelectedProductSnapshot,
}

/// How fresh an admitted query read's basis is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationQueryFreshness {
    /// Current as of admission; later commits are not reflected.
    SelectedAtAdmission,
}
