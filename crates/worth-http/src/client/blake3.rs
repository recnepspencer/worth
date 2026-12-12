//! One-shot BLAKE3-256 for generated file contents. Only unkeyed hashing:
//! one output block, no streaming state or platform-specific instructions.

type Words = [u32; 8];
const IV: Words = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];
const START: u32 = 1;
const END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;

pub(super) fn hash(input: &[u8]) -> [u8; 32] {
    let mut digest = [0; 32];
    for (out, word) in digest
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(tree(input, 0, ROOT))
    {
        out.copy_from_slice(&word.to_le_bytes());
    }
    digest
}

fn tree(input: &[u8], chunk: u64, root: u32) -> Words {
    if input.len() > 1024 {
        // The left subtree is the largest complete tree strictly smaller than the input.
        let split = input.len().next_power_of_two() / 2;
        let (left, right) = input.split_at(split);
        let mut block = [0; 16];
        let (a, b) = block.split_at_mut(8);
        a.copy_from_slice(&tree(left, chunk, 0));
        b.copy_from_slice(&tree(
            right,
            chunk + u64::try_from(split / 1024).unwrap_or_default(),
            0,
        ));
        return compress(IV, block, 0, 64, PARENT | root);
    }
    let mut cv = IV;
    let mut data = input;
    let mut flags = START;
    loop {
        let len = data.len().min(64);
        let (head, tail) = data.split_at(len);
        let mut bytes = [0; 64];
        bytes.split_at_mut(len).0.copy_from_slice(head);
        let block = bytes.as_chunks::<4>().0;
        let mut words = [0; 16];
        for (word, b) in words.iter_mut().zip(block) {
            *word = u32::from_le_bytes(*b);
        }
        if tail.is_empty() {
            return compress(
                cv,
                words,
                chunk,
                u32::try_from(len).unwrap_or_default(),
                flags | END | root,
            );
        }
        cv = compress(cv, words, chunk, 64, flags);
        flags = 0;
        data = tail;
    }
}

fn mix(a: &mut u32, b: &mut u32, c: &mut u32, d: &mut u32, x: u32, y: u32) {
    *a = a.wrapping_add(*b).wrapping_add(x);
    *d = (*d ^ *a).rotate_right(16);
    *c = c.wrapping_add(*d);
    *b = (*b ^ *c).rotate_right(12);
    *a = a.wrapping_add(*b).wrapping_add(y);
    *d = (*d ^ *a).rotate_right(8);
    *c = c.wrapping_add(*d);
    *b = (*b ^ *c).rotate_right(7);
}

fn compress(cv: Words, mut block: [u32; 16], counter: u64, len: u32, flags: u32) -> Words {
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = cv;
    let [mut i, mut j, mut k, mut l, ..] = IV;
    let [lo0, lo1, lo2, lo3, hi0, hi1, hi2, hi3] = counter.to_le_bytes();
    let mut m = u32::from_le_bytes([lo0, lo1, lo2, lo3]);
    let mut n = u32::from_le_bytes([hi0, hi1, hi2, hi3]);
    let (mut o, mut p) = (len, flags);
    for _ in 0..7 {
        let [q, r, s, t, u, v, w, x, y, z, aa, ab, ac, ad, ae, af] = block;
        mix(&mut a, &mut e, &mut i, &mut m, q, r);
        mix(&mut b, &mut f, &mut j, &mut n, s, t);
        mix(&mut c, &mut g, &mut k, &mut o, u, v);
        mix(&mut d, &mut h, &mut l, &mut p, w, x);
        mix(&mut a, &mut f, &mut k, &mut p, y, z);
        mix(&mut b, &mut g, &mut l, &mut m, aa, ab);
        mix(&mut c, &mut h, &mut i, &mut n, ac, ad);
        mix(&mut d, &mut e, &mut j, &mut o, ae, af);
        block = [s, w, t, aa, x, q, u, ad, r, ab, ac, v, z, ae, af, y];
    }
    [a ^ i, b ^ j, c ^ k, d ^ l, e ^ m, f ^ n, g ^ o, h ^ p]
}
