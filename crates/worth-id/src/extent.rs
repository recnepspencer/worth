/// Whether two closed extents share a point on every axis. Touching counts.
pub fn closed_extents_meet<T: PartialOrd, const N: usize>(
    a: (&[T; N], &[T; N]),
    b: (&[T; N], &[T; N]),
) -> bool {
    a.0.iter()
        .zip(b.1)
        .chain(b.0.iter().zip(a.1))
        .all(|(low, high)| low <= high)
}
