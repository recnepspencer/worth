//! The aligned suffix of a long byte value is one table entry. Its structural
//! header and leading remainder stay in the owning occurrence. String,
//! binary, and packed fixint arrays can share the same bytes without merging
//! their different MessagePack types.

pub(super) const ESCAPE: [u8; 3] = [0xc1, 0x80, 0x00];
const ALIGNMENT: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub(super) prefix: usize,
    pub(super) suffix: usize,
    packed_array: bool,
    header: usize,
}

pub(super) fn layout(input: &[u8]) -> Option<Layout> {
    let (width, packed_array) = match *input.first()? {
        0xc4 | 0xd9 => (1, false),
        0xc5 | 0xda => (2, false),
        0xc6 | 0xdb => (4, false),
        0xdc => (2, true),
        0xdd => (4, true),
        _ => return None,
    };
    let mut length = [0; 4];
    length[4 - width..].copy_from_slice(input.get(1..1 + width)?);
    let length = u32::from_be_bytes(length) as usize;
    let suffix = length / ALIGNMENT * ALIGNMENT;
    (suffix != 0).then_some(Layout {
        prefix: 1 + width + length % ALIGNMENT,
        suffix,
        packed_array,
        header: 1 + width,
    })
}

impl Layout {
    pub(super) fn literal(self, input: &[u8]) -> Option<&[u8]> {
        let value = input.get(..self.prefix.checked_add(self.suffix)?)?;
        (!self.packed_array || value[self.header..].is_ascii()).then_some(value)
    }

    pub(super) fn admits_reference(self, prefix: &[u8], suffix: &[u8]) -> bool {
        suffix.len() == self.suffix
            && (!self.packed_array || (prefix[self.header..].is_ascii() && suffix.is_ascii()))
    }
}
