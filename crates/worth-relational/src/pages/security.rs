//! The S.5.1 security header every page frame carries: under which key
//! scope and key version its body is sealed, which tenant it belongs to,
//! and how its authenticity is established. This build writes plaintext,
//! local pages and opens nothing else: a page naming any other header is
//! refused rather than read as plaintext.

use worth_value::KeyVersion;

use crate::Error;

/// Which key seals a page body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum KeyScope {
    /// No key: the body is stored as written.
    Plaintext,
}

/// Whose data a page holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TenantScope {
    /// The home's own, on its own media.
    Local,
}

/// What vouches for a page body.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AuthenticityClass {
    /// The store's own page checksum, and nothing a key signs.
    Local,
}

/// One page's security header, on the wire as the key scope, the key
/// version (`u32`, little-endian), the tenant scope and the authenticity
/// class: seven bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PageSecurity {
    key_scope: KeyScope,
    key_version: KeyVersion,
    tenant: TenantScope,
    authenticity: AuthenticityClass,
}

impl PageSecurity {
    pub(super) const WIRE_BYTES: usize = 7;

    /// What this build writes: plaintext under no key version, local.
    pub(super) const LOCAL: Self = Self {
        key_scope: KeyScope::Plaintext,
        key_version: KeyVersion::new(0),
        tenant: TenantScope::Local,
        authenticity: AuthenticityClass::Local,
    };

    pub(super) fn put(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.wire());
    }

    /// The header's seven bytes.
    pub(super) fn wire(self) -> [u8; Self::WIRE_BYTES] {
        let KeyScope::Plaintext = self.key_scope;
        let TenantScope::Local = self.tenant;
        let AuthenticityClass::Local = self.authenticity;
        let [v0, v1, v2, v3] = self.key_version.get().to_le_bytes();
        [0, v0, v1, v2, v3, 0, 0]
    }

    /// The header `bytes` start with, and the bytes after it; refused
    /// unless it is one this build opens.
    pub(super) fn take(bytes: &[u8]) -> Result<(Self, &[u8]), Error> {
        let Some((header, rest)) = bytes.split_first_chunk::<{ Self::WIRE_BYTES }>() else {
            return Err(Error::Corrupt(
                "a page frame ends inside its security header",
            ));
        };
        let [scope, v0, v1, v2, v3, tenant, authenticity] = *header;
        let key_version = KeyVersion::new(u32::from_le_bytes([v0, v1, v2, v3]));
        match (scope, key_version.get(), tenant, authenticity) {
            (0, 0, 0, 0) => Ok((Self::LOCAL, rest)),
            _ => Err(Error::Corrupt(
                "a page is sealed under a key, tenant or authenticity class this build does not open",
            )),
        }
    }
}
