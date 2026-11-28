// Family 4: Real ValueReader forbids unbounded whole-value materialization (read_all_to_vec).
use worth_relational_storage::internal_port::storage::residency::chunked::value_reader::ValueReader;

pub fn unbounded_value_reader_materialization(mut reader: ValueReader<'_>) -> Vec<u8> {
    reader.read_all_to_vec()
}

fn main() {}
