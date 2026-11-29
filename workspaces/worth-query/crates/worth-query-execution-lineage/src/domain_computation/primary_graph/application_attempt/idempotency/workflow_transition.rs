use super::{
    append_identity_slot as append_optional_identity_slot, WorthQueryApplicationIdempotencyBinding,
};
use sha2::{Digest, Sha256};

impl WorthQueryApplicationIdempotencyBinding {
    /// A distinct native commit namespace for accepting one original local effect.
    /// Original input, client key, source and preconditions remain in the intent.
    pub fn bind_local_workflow_settlement(
        mut self,
        transition: &[u8; 32],
        receipt: &[u8; 32],
    ) -> Self {
        self.key_identity = local_settlement_key(transition);
        self.bind_workflow_transition(transition)
            .bind_workflow_operation(receipt)
    }
    pub fn bind_workflow_deadline(mut self, transition: &[u8; 32]) -> Self {
        let mut digest = Sha256::new();
        digest.update(b"worth-query:workflow-deadline-key:v1");
        digest.update(self.key_identity);
        digest.update(transition);
        self.key_identity = digest.finalize().into();
        self.bind_workflow_transition(transition)
    }

    pub fn matches_local_workflow_settlement(
        &self,
        transition: &[u8; 32],
        receipt: &[u8; 32],
    ) -> bool {
        self.workflow_client_key_identity.is_some()
            && self.key_identity == local_settlement_key(transition)
            && self.workflow_transition_identity.as_ref() == Some(transition)
            && self.matches_workflow_operation(receipt)
    }
    pub fn matches_captured_workflow_contract_fields(
        &self,
        key: [u8; 32],
        source: Option<(u64, [u8; 32], [u8; 32])>,
        input: [u8; 32],
    ) -> bool {
        self.workflow_client_key_identity == Some(key)
            && self.source_identity == source.map(|source| source.1)
            && self.source_partition_identity == source.map(|source| source.2)
            && self.intent_identity == input
    }
    pub const fn bind_workflow_support(mut self, identity: &[u8; 32]) -> Self {
        self.workflow_support_identity = Some(*identity);
        self
    }

    pub const fn bind_workflow_transition(mut self, identity: &[u8; 32]) -> Self {
        self.workflow_transition_identity = Some(*identity);
        self
    }

    pub const fn bind_workflow_assessment(self, identity: &[u8; 32]) -> Self {
        self.bind_workflow_support(identity)
    }

    pub const fn bind_workflow_condition(self, identity: &[u8; 32]) -> Self {
        self.bind_workflow_support(identity)
    }

    pub const fn bind_workflow_operation(self, identity: &[u8; 32]) -> Self {
        self.bind_workflow_support(identity)
    }

    pub fn bind_guarded_workflow_effect(mut self, transition: &[u8; 32]) -> Self {
        self.workflow_client_key_identity = Some(self.key_identity);
        self.key_identity = guarded_effect_key(transition);
        self.bind_workflow_operation(transition)
    }

    pub fn matches_guarded_workflow_effect(&self, transition: &[u8; 32]) -> bool {
        self.workflow_client_key_identity.is_some()
            && self.key_identity == guarded_effect_key(transition)
            && self.matches_workflow_operation(transition)
    }

    pub fn matches_workflow_operation(&self, identity: &[u8; 32]) -> bool {
        self.workflow_support_identity.as_ref() == Some(identity)
    }

    pub const fn bind_workflow_approval(mut self, identity: &[u8; 32]) -> Self {
        self.workflow_approval_identity = Some(*identity);
        self
    }
}

fn local_settlement_key(transition: &[u8; 32]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"worth-query:local-workflow-settlement-key:v1");
    digest.update(transition);
    digest.finalize().into()
}

pub fn append_identity_slot(encoded: &mut String, identity: Option<[u8; 32]>) {
    if identity.is_some() {
        append_optional_identity_slot(encoded, "workflow-transition", identity);
    }
}

pub fn append_support_identity_slot(encoded: &mut String, identity: Option<[u8; 32]>) {
    if identity.is_some() {
        append_optional_identity_slot(encoded, "workflow-support", identity);
    }
}

fn guarded_effect_key(transition: &[u8; 32]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"worth-query:guarded-workflow-effect-key:v1");
    digest.update(transition);
    digest.finalize().into()
}

pub fn append_client_key_identity_slot(encoded: &mut String, identity: Option<[u8; 32]>) {
    if identity.is_some() {
        append_optional_identity_slot(encoded, "workflow-client-key", identity);
    }
}

pub fn append_approval_identity_slot(encoded: &mut String, identity: Option<[u8; 32]>) {
    if identity.is_some() {
        append_optional_identity_slot(encoded, "workflow-approval", identity);
    }
}
