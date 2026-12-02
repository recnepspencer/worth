use bank_domain::proposals::BankIdempotencyKey;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;
use worth_query_host::facade::product::WorthQueryProductBranch;

#[derive(Clone)]
pub struct BankMutationControls {
    request: WorthQueryRequestScope,
    idempotency_key: BankIdempotencyKey,
    branch: Option<WorthQueryProductBranch>,
}

impl BankMutationControls {
    pub const fn new(request: WorthQueryRequestScope, idempotency_key: BankIdempotencyKey) -> Self {
        Self {
            request,
            idempotency_key,
            branch: None,
        }
    }

    /// Admits the mutation on `branch` instead of the serving branch. The
    /// principal's abilities, and the branch's protection, are asked there.
    #[must_use]
    pub const fn on_branch(mut self, branch: WorthQueryProductBranch) -> Self {
        self.branch = Some(branch);
        self
    }

    pub const fn request(&self) -> &WorthQueryRequestScope {
        &self.request
    }

    pub const fn idempotency_key(&self) -> &BankIdempotencyKey {
        &self.idempotency_key
    }

    pub(in crate::ordinary::mutation) fn into_parts(
        self,
    ) -> (
        WorthQueryRequestScope,
        BankIdempotencyKey,
        Option<WorthQueryProductBranch>,
    ) {
        (self.request, self.idempotency_key, self.branch)
    }
}
