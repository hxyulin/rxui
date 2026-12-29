use super::*;
use crate::scene::Write;

fn left(missed: &[Range<u32>], writes: &[Range<u32>]) -> Vec<Range<u32>> {
    let mut start = 0;
    let writes: Vec<_> = writes
        .iter()
        .map(|range| {
            let data = start..start + range.end - range.start;
            start = data.end;
            Write {
                at: range.start,
                data,
            }
        })
        .collect();
    let mut left = Vec::new();
    without(&mut missed.to_vec(), &writes, &mut left);
    left
}

#[test]
#[expect(clippy::single_range_in_vec_init, reason = "lists of ranges")]
fn a_buffer_copies_only_what_it_missed_and_does_not_get_now() {
    assert_eq!(left(&[0..10], &[]), [0..10]);
    assert_eq!(left(&[0..10], &[2..4, 6..8]), [0..2, 4..6, 8..10]);
    assert_eq!(left(&[0..10], &[6..8, 2..4]), [0..2, 4..6, 8..10]);
    assert_eq!(left(&[0..10], &[0..10]), []);
    assert_eq!(left(&[3..5], &[0..10]), []);
    // Two frames changed the same instances, or neighbors.
    assert_eq!(left(&[4..6, 5..9, 0..2, 4..6], &[]), [0..2, 4..9]);
    assert_eq!(left(&[0..2, 2..4], &[]), [0..4]);
    assert_eq!(left(&[0..8, 2..4], &[3..5]), [0..3, 5..8]);
    assert_eq!(left(&[2..2], &[]), []);
}
