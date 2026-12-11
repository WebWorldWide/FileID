//! Planned activation memory. From a plan's steps and where each operator's output buffer comes
//! from ([`crate::ops::Op::buffers`]: a new one, or an owned input's, written in place), every
//! buffer a run takes from the session gets a lifetime interval. The buffers are placed, longest
//! first, into the fewest slots whose earlier occupants are dead by then (best fit by size over
//! the intervals), and each run takes every request from its slot. A session keeps one buffer per
//! slot, sized to the longest request any of its plans puts there, instead of a free list that
//! grows to every size it was ever asked for.

use std::sync::Arc;

/// Where each request of a run goes.
#[derive(Debug)]
pub struct Layout {
    /// Per request, in order: its length in floats and its slot, or [`OWN`] for a buffer that
    /// leaves the run (a graph output) and so gets an allocation of its own.
    requests: Vec<(usize, u32)>,
    /// Floats each slot holds, longest first.
    slots: Vec<usize>,
}

const OWN: u32 = u32::MAX;

impl Layout {
    /// `requests[i]` is request `i`'s length and the clock ticks of its request and its return
    /// (`None` when it never comes back). Ticks are distinct and increase through the run.
    pub fn plan(requests: &[(usize, usize, Option<usize>)]) -> Layout {
        // Longest first, earliest first among equals. A plan is made once per shape from a few
        // hundred requests, so an insertion into place rather than another `slice::sort` copy.
        let mut order: Vec<usize> = Vec::new();
        for (i, r) in requests.iter().enumerate().filter(|(_, r)| r.2.is_some()) {
            order.insert(order.partition_point(|&j| requests[j].0 >= r.0), i);
        }
        let mut slots: Vec<usize> = Vec::new();
        let mut assigned = vec![OWN; requests.len()];
        for i in order {
            let (len, from, to) = requests[i];
            let to = to.unwrap_or(usize::MAX);
            let busy = |s: usize| {
                (0..requests.len())
                    .any(|j| assigned[j] as usize == s && requests[j].1 <= to && from <= requests[j].2.unwrap_or(0))
            };
            // Slots are made longest first, so the last free one fits best.
            let slot = (0..slots.len()).rev().find(|s| !busy(*s)).unwrap_or_else(|| {
                slots.push(len);
                slots.len() - 1
            });
            assigned[i] = slot as u32;
        }
        Layout {
            requests: requests.iter().zip(assigned).map(|(r, s)| (r.0, s)).collect(),
            slots,
        }
    }
}

/// A run following a layout.
pub struct Replay {
    pub layout: Arc<Layout>,
    pub next: usize,
    /// A request did not match the layout; the rest of the run allocates on its own.
    pub diverged: bool,
}

/// A session's slot buffers: each slot's buffer (absent while a value holds it), the address it
/// lives at, to know a returned buffer's slot, and the floats it holds.
#[derive(Default)]
pub struct Slots(Vec<(Option<Vec<f32>>, usize, usize)>);

impl Slots {
    /// Makes every slot `layout` uses present and large enough.
    pub fn fit(&mut self, layout: &Layout) {
        if self.0.len() < layout.slots.len() {
            self.0.resize(layout.slots.len(), (None, 0, 0));
        }
        for (slot, &need) in self.0.iter_mut().zip(&layout.slots) {
            if slot.0.is_none() || slot.2 < need {
                // Freed before the new one is made, so the two never coexist.
                slot.0 = None;
                slot.2 = slot.2.max(need);
                let buffer = vec![0f32; slot.2];
                slot.1 = buffer.as_ptr() as usize;
                slot.0 = Some(buffer);
            }
        }
    }

    /// The next request of a replay: its slot's buffer at `len` floats, or `None` when the run has
    /// left the layout.
    pub fn take(&mut self, replay: &mut Replay, len: usize) -> Option<Vec<f32>> {
        let &(want, slot) = replay.layout.requests.get(replay.next)?;
        if want != len {
            return None;
        }
        replay.next += 1;
        if slot == OWN {
            return Some(vec![0f32; len]);
        }
        let mut buffer = self.0.get_mut(slot as usize)?.0.take()?;
        buffer.resize(len, 0.0);
        Some(buffer)
    }

    /// Puts a returned buffer back in its slot; hands back any other.
    pub fn put(&mut self, buffer: Vec<f32>) -> Option<Vec<f32>> {
        let at = buffer.as_ptr() as usize;
        match self.0.iter_mut().find(|s| s.1 == at && s.0.is_none() && buffer.capacity() >= s.2) {
            Some(slot) => {
                slot.0 = Some(buffer);
                None
            }
            None => Some(buffer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_shared_by_buffers_that_never_live_at_once() {
        // a [0, 3], b [1, 2], c [4, 6], d [5, 7], e never returned.
        let layout = Layout::plan(&[
            (100, 0, Some(3)),
            (40, 1, Some(2)),
            (90, 4, Some(6)),
            (50, 5, Some(7)),
            (10, 8, None),
        ]);
        assert_eq!(layout.slots, [100, 50]);
        assert_eq!(layout.requests, [(100, 0), (40, 1), (90, 0), (50, 1), (10, OWN)]);
    }

    #[test]
    fn best_fit_takes_the_smallest_free_slot() {
        // Two slots exist (100, 60); a later 50 that overlaps neither takes the 60.
        let layout = Layout::plan(&[(100, 0, Some(2)), (60, 1, Some(3)), (50, 4, Some(5))]);
        assert_eq!(layout.requests[2], (50, 1));
        assert_eq!(layout.slots, [100, 60]);
    }

    #[test]
    fn replays_take_slots_and_leave_on_a_mismatch() {
        let layout = Arc::new(Layout::plan(&[(8, 0, Some(1)), (4, 2, None)]));
        let mut slots = Slots::default();
        slots.fit(&layout);
        let mut replay = Replay {
            layout: layout.clone(),
            next: 0,
            diverged: false,
        };
        let a = slots.take(&mut replay, 8).unwrap();
        assert!(slots.put(a).is_none());
        let own = slots.take(&mut replay, 4).unwrap();
        assert_eq!(own.len(), 4);
        assert!(slots.put(own).is_some());
        let mut again = Replay {
            layout,
            next: 0,
            diverged: false,
        };
        assert!(slots.take(&mut again, 9).is_none());
    }
}
