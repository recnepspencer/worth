//! The identity a WAL member frame declares:
//! `group-<hex>-member-<hex>-<hex fingerprint>`, lowercase hex, rendered into
//! one exactly sized buffer.

const DIGITS: &[u8; 16] = b"0123456789abcdef";
const RENDERED_BYTES: usize = "group-".len() + "-member-".len() + "-".len() + 3 * 64;

pub(super) struct DeclaredMemberIdentity([u8; RENDERED_BYTES]);

impl DeclaredMemberIdentity {
    pub(super) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("member identity contains only ASCII")
    }
}

pub(super) fn render(
    group: [u8; 32],
    member: [u8; 32],
    fingerprint: [u8; 32],
) -> DeclaredMemberIdentity {
    let mut identity = [0; RENDERED_BYTES];
    let mut target = identity.as_mut_slice();
    for (prefix, digest) in [
        (b"group-".as_slice(), group),
        (b"-member-".as_slice(), member),
        (b"-".as_slice(), fingerprint),
    ] {
        let (text, rest) = target.split_at_mut(prefix.len());
        text.copy_from_slice(prefix);
        let (hex, rest) = rest.split_at_mut(64);
        for (pair, byte) in hex.as_chunks_mut::<2>().0.iter_mut().zip(digest) {
            pair[0] = DIGITS[usize::from(byte >> 4)];
            pair[1] = DIGITS[usize::from(byte & 0x0f)];
        }
        target = rest;
    }
    DeclaredMemberIdentity(identity)
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn rendering_matches_the_declared_lowercase_hex_format_for_every_byte_value() {
        let spread = |offset: u8| -> [u8; 32] {
            std::array::from_fn(|index| (index as u8).wrapping_mul(37).wrapping_add(offset))
        };
        let hex = |bytes: [u8; 32]| -> String {
            bytes.iter().map(|byte| format!("{byte:02x}")).collect()
        };
        // Eight shifted arrays cover all 256 byte values in every nibble.
        for offset in (0..=255_u8).step_by(32) {
            let (group, member, fingerprint) =
                (spread(offset), spread(offset ^ 0x5a), [offset; 32]);
            assert_eq!(
                render(group, member, fingerprint).as_str(),
                format!(
                    "group-{}-member-{}-{}",
                    hex(group),
                    hex(member),
                    hex(fingerprint)
                ),
            );
        }
        assert_eq!(
            render([0xab; 32], [0; 32], [0xff; 32]).as_str(),
            format!(
                "group-{}-member-{}-{}",
                "ab".repeat(32),
                "00".repeat(32),
                "ff".repeat(32)
            ),
        );
    }
}
