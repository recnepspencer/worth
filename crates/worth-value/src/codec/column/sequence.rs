//! Project a wire list without collecting its elements in a second vector.
use super::{ColumnReader, ColumnWriter, Error, WorthBinaryValue};

impl ColumnWriter {
    /// Write the same list as a Vec, including the nesting level and
    /// cumulative item charge. The slice fixes the count before projection.
    pub fn write_list<T: WorthBinaryValue, U>(
        &mut self,
        items: &[U],
        project: impl Fn(&U) -> T,
    ) -> Result<(), Error> {
        self.descend(|out| {
            out.put_items(items.len())?;
            items.iter().try_for_each(|item| out.write(&project(item)))
        })
    }

    /// A scalar or a sequence. The arity word 1 selects one fixed field.
    /// Every other arity is an ordinary, fully charged variable-length list.
    pub fn write_scalar_or_list<T: WorthBinaryValue>(
        &mut self,
        count: usize,
        field: impl Fn(usize) -> Result<T, Error>,
    ) -> Result<(), Error> {
        self.descend(|out| {
            if count == 1 {
                out.put_u32(1);
            } else {
                out.put_items(count)?;
            }
            (0..count).try_for_each(|i| out.write(&field(i)?))
        })
    }
}

impl ColumnReader<'_> {
    /// Read the arity union written by [`ColumnWriter::write_scalar_or_list`].
    /// A scalar has fixed work like `[T; 1]`. Check the whole sequence
    /// against the input and budget before reserving, as for `read_list`.
    pub fn read_scalar_or_list<T: WorthBinaryValue, U, L>(
        &mut self,
        start: impl FnOnce(Vec<U>) -> L,
        push: impl FnMut(&mut L, T),
    ) -> Result<L, Error> {
        self.nested(|input| {
            let count = input.take_count(T::MIN_WIRE_BYTES)?;
            if count != 1 {
                input.spend_items(count)?;
            }
            input.elements(count, start, push)
        })
    }
}
