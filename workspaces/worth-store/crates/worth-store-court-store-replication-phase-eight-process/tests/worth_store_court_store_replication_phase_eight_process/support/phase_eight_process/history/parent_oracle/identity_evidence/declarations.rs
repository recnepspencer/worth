pub(crate) use {
    crate::history::parent_oracle::evidence_digest::DigestBuilder,
    crate::phase_eight_process::history::parent_oracle::artifact_facts::observe_artifact_at_path,
};

pub(crate) struct IdentityEvidence {
    pub(crate) generation_link_count: u64,
    pub(crate) generation_link_digest: [u8; 32],
}

pub(crate) fn derive(files: &[(String, Vec<u8>)]) -> IdentityEvidence {
    let mut generation_digest = crate::history::parent_oracle::evidence_digest::DigestBuilder::new(
        b"worth.store.recovery-observer.generation-link.v1",
    );
    let mut generation_link_count = 0;
    for (path, bytes) in files {
        let facts = observe_artifact_at_path(path, bytes);
        generation_link_count += u64::from(facts.generation);
        if facts.generation_links.observations() > 0 {
            let mut record = Vec::with_capacity(path.len() + 32);
            record.extend_from_slice(path.as_bytes());
            record.extend_from_slice(&facts.generation_links.digest());
            generation_digest.record(&record);
        }
    }
    let generation_digest = generation_digest.finish();
    IdentityEvidence {
        generation_link_count,
        generation_link_digest: generation_digest.digest(),
    }
}
