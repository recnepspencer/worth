/// Why a verifier cannot be bound to a declared operation in this runtime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryInboundVerifierInstallationDenial {
    ForeignSchemaBinding,
    NoDeclaredInbound,
    IncompatibleVerifier,
    CompletionOperationMismatch,
    AlreadyInstalled,
}
