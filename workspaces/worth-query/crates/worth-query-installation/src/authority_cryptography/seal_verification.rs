//! A seal check carried on the immutable installed object it covers.
//!
//! An installed object's transcript fields and its seal never change after
//! installation, so a seal that verified under one package authority key
//! verifies under that key forever. The object remembers that key; a later
//! check under an equal key (compared in constant time) is that same proof.
//! Any other key, or no record, runs the full HMAC check, and a failed check
//! records nothing.
use std::fmt::{Debug, Formatter};
use std::sync::OnceLock;

use super::{PackageAuthorityKey, REDACTED_KEY};

#[derive(Clone, Default)]
pub(crate) struct AuthoritySealVerification(OnceLock<PackageAuthorityKey>);

impl AuthoritySealVerification {
    /// The record of a seal its installer just derived under `key` from the
    /// object's own fields.
    pub(crate) fn sealed_under(key: &PackageAuthorityKey) -> Self {
        Self(OnceLock::from(key.clone()))
    }

    /// Whether the object's seal verifies under `key`; `verify` is the full
    /// check and runs unless this record already holds an equal key.
    pub(crate) fn verifies_under(
        &self,
        key: &PackageAuthorityKey,
        verify: impl FnOnce() -> bool,
    ) -> bool {
        if self.0.get().is_some_and(|verified| verified.matches(key)) {
            return true;
        }
        let verified = verify();
        if verified {
            // A concurrent verification under another key keeps its record;
            // this key then simply keeps running the full check.
            let _ = self.0.set(key.clone());
        }
        verified
    }
}

impl Debug for AuthoritySealVerification {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(REDACTED_KEY)
    }
}

#[cfg(test)]
mod tests {
    use super::super::InstallationAuthorityRootKey;
    use super::*;
    use std::cell::Cell;

    fn package_key(root: u8, generation: u64) -> PackageAuthorityKey {
        InstallationAuthorityRootKey::generate_with(|bytes| {
            bytes.fill(root);
            Ok(())
        })
        .expect("a filled root key")
        .derive_package_key(7, generation, b"package", b"admission")
    }

    #[test]
    fn a_seal_sealed_under_a_key_verifies_under_that_key_without_the_full_check() {
        let key = package_key(0x11, 3);
        let record = AuthoritySealVerification::sealed_under(&key);
        let full_checks = Cell::new(0);

        assert!(record.verifies_under(&package_key(0x11, 3), || {
            full_checks.set(full_checks.get() + 1);
            false
        }));
        assert_eq!(full_checks.get(), 0);
    }

    #[test]
    fn a_different_key_always_runs_the_full_check_and_keeps_its_verdict() {
        let record = AuthoritySealVerification::sealed_under(&package_key(0x11, 3));
        let rotated = package_key(0x11, 4);
        let foreign = package_key(0x22, 3);
        let full_checks = Cell::new(0);
        let refuse = || {
            full_checks.set(full_checks.get() + 1);
            false
        };

        assert!(!record.verifies_under(&rotated, refuse));
        assert!(!record.verifies_under(&foreign, refuse));
        assert!(!record.verifies_under(&rotated, refuse));
        assert_eq!(full_checks.get(), 3);
    }

    #[test]
    fn a_failed_check_records_nothing_and_a_later_success_is_remembered() {
        let record = AuthoritySealVerification::default();
        let key = package_key(0x33, 1);
        let full_checks = Cell::new(0);

        assert!(!record.verifies_under(&key, || {
            full_checks.set(full_checks.get() + 1);
            false
        }));
        assert!(record.verifies_under(&key, || {
            full_checks.set(full_checks.get() + 1);
            true
        }));
        assert!(record.verifies_under(&key, || {
            full_checks.set(full_checks.get() + 1);
            false
        }));
        assert_eq!(full_checks.get(), 2);
    }

    #[test]
    fn the_record_redacts_its_key() {
        let record = AuthoritySealVerification::sealed_under(&package_key(0x5a, 1));
        assert_eq!(format!("{record:?}"), REDACTED_KEY);
    }
}
