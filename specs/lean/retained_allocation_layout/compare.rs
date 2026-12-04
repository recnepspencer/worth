#[allow(dead_code)]
#[path = "../../../crates/worth-foundational/src/allocation_layout.rs"]
mod allocation_layout;

use allocation_layout::{arc_slice_bytes, vec_bytes};
use std::io::{self, BufRead};

#[repr(align(64))]
struct AlignedByte(u8);

#[repr(align(64))]
struct AlignedEmpty;

fn layout<T>(count: usize, arc: &str, vector: &str) {
    let expected = |text: &str| {
        if text == "overflow" {
            None
        } else {
            Some(text.parse::<usize>().unwrap())
        }
    };
    assert_eq!(
        vec_bytes::<T>(count),
        expected(vector),
        "Vec capacity {count}"
    );
    assert_eq!(
        arc_slice_bytes::<T>(count),
        expected(arc),
        "Arc length {count}"
    );
}

fn main() {
    if std::env::args().len() == 1 {
        println!("{}", std::mem::size_of::<usize>());
        return;
    }
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let words: Vec<_> = line.split_whitespace().collect();
        let [size, align, count, vector, arc] = words[..] else {
            panic!("invalid Lean layout case: {line}");
        };
        let count = count.parse().unwrap();
        match (size, align) {
            ("1", "1") => layout::<u8>(count, arc, vector),
            ("8", "8") => layout::<u64>(count, arc, vector),
            ("64", "64") => layout::<AlignedByte>(count, arc, vector),
            ("0", "64") => layout::<AlignedEmpty>(count, arc, vector),
            _ => panic!("unsupported Lean layout case: {line}"),
        }
    }
}
