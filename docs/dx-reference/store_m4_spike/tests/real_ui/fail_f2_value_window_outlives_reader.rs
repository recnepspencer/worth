// Family 2: Borrowed window slice from real ValueReader cannot outlive drop(reader).
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::ValueReader;

pub fn escape_value_reader_window<'a>(mut reader: ValueReader<'a>) -> Option<&'a [u8]> {
    let window = reader.next_window().ok().flatten();
    drop(reader);
    window
}

fn main() {}
