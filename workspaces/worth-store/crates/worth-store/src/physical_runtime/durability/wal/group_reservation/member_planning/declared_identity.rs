//! The identity a WAL member frame declares:
//! `group-<hex>-member-<hex>-<hex fingerprint>`, lowercase hex, rendered into
//! one exactly sized buffer.

const DIGITS: &[u8; 16] = b"0123456789abcdef";
const RENDERED_BYTES: usize = "group-".len() + "-member-".len() + "-".len() + 3 * 64;

pub(super) fn render(group: [u8; 32], member: [u8; 32], fingerprint: [u8; 32]) -> String {
    let mut identity = String::with_capacity(RENDERED_BYTES);
    identity.push_str("group-");
    push_hex(&mut identity, group);
    identity.push_str("-member-");
    push_hex(&mut identity, member);
    identity.push('-');
    push_hex(&mut identity, fingerprint);
    debug_assert_eq!(identity.len(), RENDERED_BYTES);
    identity
}

fn push_hex(target: &mut String, bytes: [u8; 32]) {
    for byte in bytes {
        target.push(char::from(DIGITS[usize::from(byte >> 4)]));
        target.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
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
                render(group, member, fingerprint),
                format!(
                    "group-{}-member-{}-{}",
                    hex(group),
                    hex(member),
                    hex(fingerprint)
                ),
            );
        }
        assert_eq!(
            render([0xab; 32], [0; 32], [0xff; 32]),
            format!(
                "group-{}-member-{}-{}",
                "ab".repeat(32),
                "00".repeat(32),
                "ff".repeat(32)
            ),
        );
    }
}
