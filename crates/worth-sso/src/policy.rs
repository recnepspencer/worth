/// A classical signature algorithm some external relying parties still need.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InteropAlg {
    EdDsa,
    Es256,
}

/// Which signature algorithms a verifier admits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TokenPolicy {
    /// Both halves of the hybrid signature, and nothing else.
    #[default]
    HybridPqOnly,
    /// Hybrid tokens, and classical tokens of the listed algorithms.
    InteropAllowed(&'static [InteropAlg]),
}

/// Every algorithm a token header can name. There is no unsigned variant,
/// so a header naming one does not parse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TokenAlg {
    Hybrid,
    Interop(InteropAlg),
}

impl TokenAlg {
    pub(crate) const fn wire_name(self) -> &'static str {
        match self {
            Self::Hybrid => "MLDSA65-Ed25519",
            Self::Interop(InteropAlg::EdDsa) => "EdDSA",
            Self::Interop(InteropAlg::Es256) => "ES256",
        }
    }

    pub(crate) fn from_wire_name(name: &str) -> Option<Self> {
        [
            Self::Hybrid,
            Self::Interop(InteropAlg::EdDsa),
            Self::Interop(InteropAlg::Es256),
        ]
        .into_iter()
        .find(|alg| alg.wire_name() == name)
    }
}
