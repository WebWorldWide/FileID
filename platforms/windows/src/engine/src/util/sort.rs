//! Stable sorts for cold paths that share one compiled sort. Every `slice.sort_by(closure)` site compiles its own
//! copy of the standard library's stable sort (5–7 KB each, about 130 sites). These sort a `u32` index permutation
//! through a `dyn` comparator, so all callers share one copy, then move the elements into place. The result equals
//! the standard stable sort's whenever the comparator is a total order. Not for comparators that can see NaN through
//! `partial_cmp(..).unwrap_or(Equal)`: there the two sorts can order differently (or only one panics). Each
//! comparison is an indirect call, so hot loops stay on the standard sorts (DECISIONS 2026-12-10).

use std::cmp::Ordering;

pub(crate) fn sort_by<T>(v: &mut [T], mut compare: impl FnMut(&T, &T) -> Ordering) {
    if v.len() < 2 {
        return;
    }
    let order = sorted_order(v.len(), &mut |a, b| compare(&v[a], &v[b]));
    permute(v, order);
}

pub(crate) fn sort_by_key<T, K: Ord>(v: &mut [T], mut key: impl FnMut(&T) -> K) {
    sort_by(v, |a, b| key(a).cmp(&key(b)));
}

pub(crate) fn sort<T: Ord>(v: &mut [T]) {
    sort_by(v, T::cmp);
}

#[inline(never)]
fn sorted_order(len: usize, compare: &mut dyn FnMut(usize, usize) -> Ordering) -> Vec<u32> {
    let len = u32::try_from(len).expect("sort helper slices hold fewer than 2^32 items");
    let mut order: Vec<u32> = (0..len).collect();
    order.sort_by(|&a, &b| compare(a as usize, b as usize));
    order
}

/// Moves `v[order[i]]` to position `i`, one cycle at a time; `order` marks finished positions as it goes.
fn permute<T>(v: &mut [T], mut order: Vec<u32>) {
    for start in 0..v.len() {
        let mut at = start;
        loop {
            let from = order[at] as usize;
            order[at] = at as u32;
            if from == start {
                break;
            }
            v.swap(at, from);
            at = from;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::prop;

    #[test]
    fn matches_the_standard_stable_sort() {
        prop::check(
            "util::sort::sort_by",
            400,
            |g| g.vec(0..=300, |g| (g.usize(0..=12), g.u32())),
            |items| {
                let mut expected = items.clone();
                expected.sort_by(|a, b| a.0.cmp(&b.0));
                let mut got = items.clone();
                sort_by(&mut got, |a, b| a.0.cmp(&b.0));
                assert_eq!(got, expected);
                let mut got = items.clone();
                sort_by_key(&mut got, |item| std::cmp::Reverse(item.0));
                expected = items.clone();
                expected.sort_by_key(|item| std::cmp::Reverse(item.0));
                assert_eq!(got, expected);
                let mut got = items.clone();
                sort(&mut got);
                expected = items.clone();
                expected.sort();
                assert_eq!(got, expected);
            },
        );
    }

    #[test]
    fn moves_owned_values_without_losing_any() {
        let mut names: Vec<String> = ["pear", "fig", "apple", "fig", "kiwi", "date"].map(String::from).to_vec();
        sort_by_key(&mut names, String::len);
        assert_eq!(names, ["fig", "fig", "pear", "kiwi", "date", "apple"]);
        let mut empty: Vec<String> = Vec::new();
        sort(&mut empty);
        let mut one = vec![String::from("only")];
        sort(&mut one);
        assert_eq!(one, ["only"]);
    }

    #[test]
    fn a_panicking_comparator_leaves_the_slice_unchanged() {
        let mut v = vec![3, 1, 2];
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            sort_by(&mut v, |a: &i32, b: &i32| if *a == 2 || *b == 2 { panic!("boom") } else { a.cmp(b) });
        }));
        assert!(caught.is_err());
        assert_eq!(v, [3, 1, 2]);
    }
}
