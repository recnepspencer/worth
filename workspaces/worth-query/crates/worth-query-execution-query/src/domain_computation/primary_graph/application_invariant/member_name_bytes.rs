use worth_relational::facade::schema::NativeMemberKey;

/// Semantic name bytes examined while comparing or hashing a logical member.
pub(super) fn member_name_bytes(key: &NativeMemberKey) -> Option<usize> {
    match key {
        NativeMemberKey::Entity(_) => Some(0),
        NativeMemberKey::Projected(member) => member
            .domain
            .schema
            .0
            .len()
            .checked_add(member.domain.name.len())
            .and_then(|bytes| bytes.checked_add(member.case.len())),
    }
}
