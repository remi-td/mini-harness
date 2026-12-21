pub fn difference(expected: i64, actual: i64) -> Option<i64> {
    actual.checked_sub(expected)
}

#[test]
fn signed_cents() {
    assert_eq!(difference(10, 15), Some(5));
    assert_eq!(difference(-1, i64::MAX), None);
}
