//! Planned activation memory. From a plan's steps and what each operator asks the session for
//! ([`crate::ops::Op::buffers`]: an output buffer or an input's, written in place, and scratch),
//! every buffer a run takes gets a lifetime interval. The buffers are placed, largest first, into
//! the fewest slots whose earlier occupants are dead by then (best fit by size over the
//! intervals), and each run takes every request from its slot. A session keeps one buffer per
//! slot, sized to the largest request any of its plans puts there, instead of a free list that
//! grows to every size it was ever asked for.

use std::sync::Arc;

/// Where each request of a run goes.
#[derive(Debug)]
pub struct Layout {
    /// Per request, in order: its length in floats and its slot, or [`OWN`] for a buffer that
    /// leaves the run (a graph output) and so gets an allocation of its own.
    requests: Vec<(usize, u32)>,
    /// Floats each slot holds, largest first.
    slots: Vec<usize>,
}

pub const OWN: u32 = u32::MAX;

impl Layout {
    /// `requests[i]` is request `i`'s length and the clock ticks of its request and its return
    /// (`None` when it never came back). Ticks are distinct and increase through the run.
    pub fn plan(requests: &[(usize, usize, Option<usize>)]) -> Layout {
        let mut order: Vec<usize> = (0..requests.len()).filter(|i| requests[*i].2.is_some()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(requests[i].0), requests[i].1));
        let mut slots: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
        let mut assigned = vec![OWN; requests.len()];
        for i in order {
            let (len, from, to) = (requests[i].0, requests[i].1, requests[i].2.unwrap_or(usize::MAX));
            let free = |busy: &[(usize, usize)]| busy.iter().all(|&(a, b)| to < a || from > b);
            // Every slot already holds something at least this long, so the smallest free one fits best.
            let best = slots
                .iter()
                .enumerate()
                .filter(|(_, (_, busy))| free(busy))
                .min_by_key(|(_, (cap, _))| *cap)
                .map(|(s, _)| s);
            let s = best.unwrap_or_else(|| {
                slots.push((len, Vec::new()));
                slots.len() - 1
            });
            slots[s].1.push((from, to));
            assigned[i] = u32::try_from(s).unwrap_or(OWN);
        }
        Layout {
            requests: requests.iter().zip(assigned).map(|(r, s)| (r.0, s)).collect(),
            slots: slots.into_iter().map(|(cap, _)| cap).collect(),
        }
    }

    #[cfg(test)]
    fn floats(&self) -> usize {
        self.slots.iter().sum()
    }
}

/// A run following a layout.
pub struct Replay {
    pub layout: Arc<Layout>,
    pub next: usize,
    /// A request did not match the layout; the rest of the run allocates on its own.
    pub diverged: bool,
}

/// A session's slot buffers and the address each lives at, to know a returned buffer's slot.
#[derive(Default)]
pub struct Slots {
    buffers: Vec<Option<Vec<f32>>>,
    homes: Vec<usize>,
    /// Floats each slot must hold.
    sizes: Vec<usize>,
}

impl Slots {
    /// Makes every slot `layout` uses present and large enough, with the smallest of `spare` that
    /// holds a slot before any new allocation.
    pub fn fit(&mut self, layout: &Layout, spare: &mut Vec<Vec<f32>>) {
        if self.buffers.len() < layout.slots.len() {
            self.buffers.resize_with(layout.slots.len(), || None);
            self.homes.resize(layout.slots.len(), 0);
            self.sizes.resize(layout.slots.len(), 0);
        }
        for (s, &need) in layout.slots.iter().enumerate() {
            self.sizes[s] = self.sizes[s].max(need);
            if self.buffers[s].as_ref().is_some_and(|b| b.capacity() >= need) {
                continue;
            }
            if let Some(small) = self.buffers[s].take() {
                spare.push(small);
            }
            let best = spare
                .iter()
                .enumerate()
                .filter(|(_, b)| b.capacity() >= need)
                .min_by_key(|(_, b)| b.capacity())
                .map(|(i, _)| i);
            let buffer = match best {
                Some(i) => spare.swap_remove(i),
                None => vec![0f32; need],
            };
            self.homes[s] = buffer.as_ptr() as usize;
            self.buffers[s] = Some(buffer);
        }
    }

    /// Empties every slot into `spare`, for a run without a layout.
    pub fn release(&mut self, spare: &mut Vec<Vec<f32>>) {
        self.homes.clear();
        self.sizes.clear();
        spare.extend(self.buffers.drain(..).flatten());
    }

    /// Request `index` of a replay: its slot's buffer at `len` floats, or `None` when the run has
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
        let mut buffer = self.buffers.get_mut(slot as usize)?.take()?;
        if buffer.len() >= len {
            buffer.truncate(len);
        } else {
            buffer.resize(len, 0.0);
        }
        Some(buffer)
    }

    /// Puts a returned buffer back in its slot; hands back any other.
    pub fn put(&mut self, buffer: Vec<f32>) -> Option<Vec<f32>> {
        let at = buffer.as_ptr() as usize;
        match self.homes.iter().position(|h| *h == at) {
            Some(s) if self.buffers[s].is_none() && buffer.capacity() >= self.sizes[s] => {
                self.buffers[s] = Some(buffer);
                None
            }
            _ => Some(buffer),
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
        assert_eq!(
            layout.requests,
            [(100, 0), (40, 1), (90, 0), (50, 1), (10, OWN)]
        );
        assert_eq!(layout.floats(), 150);
    }

    #[test]
    fn best_fit_takes_the_smallest_free_slot() {
        // Two slots exist (100, 60); a later 50 that overlaps neither takes the 60.
        let layout = Layout::plan(&[(100, 0, Some(2)), (60, 1, Some(3)), (50, 4, Some(5))]);
        assert_eq!(layout.requests[2], (50, 1));
        assert_eq!(layout.floats(), 160);
    }

    #[test]
    fn replays_take_slots_and_leave_on_a_mismatch() {
        let layout = Arc::new(Layout::plan(&[(8, 0, Some(1)), (4, 2, None)]));
        let mut slots = Slots::default();
        slots.fit(&layout, &mut Vec::new());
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
