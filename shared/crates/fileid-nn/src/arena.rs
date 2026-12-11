//! Planned activation memory. From a plan's steps and where each operator's output buffer comes
//! from ([`crate::ops::Op::buffers`]: a new one, or an owned input's, written in place), every
//! buffer a run takes from the session gets a lifetime interval. The buffers are placed, longest
//! first, into the fewest slots whose earlier occupants are dead by then, and each run takes every
//! request from its slot. A session keeps one buffer per slot, sized to the longest request any of
//! its plans puts there, instead of a free list that grows to every size it was ever asked for.

use std::sync::Arc;

/// Where each request of a run goes.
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
        let mut slots: Vec<usize> = Vec::new();
        let mut assigned = vec![OWN; requests.len()];
        // Longest first, earliest first among equals: a plan is made once per shape from a few
        // hundred requests, so a selection rather than another `slice::sort` copy.
        while let Some(i) = (0..requests.len())
            .filter(|i| assigned[*i] == OWN && requests[*i].2.is_some())
            .min_by_key(|i| (usize::MAX - requests[*i].0, *i))
        {
            let (len, from, to) = requests[i];
            let to = to.unwrap_or(usize::MAX);
            // Per slot: whether it is busy during the request, and when its last occupant before the
            // request let go of it.
            let state = |s: usize| {
                (0..requests.len())
                    .filter(|j| assigned[*j] as usize == s)
                    .fold((false, 0), |(busy, last), j| {
                        let (a, b) = (requests[j].1, requests[j].2.unwrap_or(0));
                        (
                            busy || (a <= to && from <= b),
                            if b < from { last.max(b) } else { last },
                        )
                    })
            };
            // Every slot fits, since slots are made longest first. The one let go of last is the
            // likeliest to be in the caches; on RAM++ the smallest one (best fit) cost 2-3% more CPU.
            let slot = (0..slots.len())
                .map(|s| (state(s), s))
                .filter(|((busy, _), _)| !busy)
                .max_by_key(|((_, last), s)| (*last, *s))
                .map(|(_, s)| s)
                .unwrap_or_else(|| {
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

/// On macOS, a slot needing more than the first count of floats (1 MiB) gets at least the second
/// (one float past 2 MiB), so libmalloc makes it a VM region of its own instead of a block in its
/// shared medium regions. BGE's 1.5 MB attention
/// score slot there made the in-place scale and mask steps 4x slower in most processes (Div 2.72
/// → 0.64 ms per 4x64 run at 8 threads); padding face mesh's 512 KB slot the same way cost it 9%,
/// so smaller slots stay as they are. Pages past what a run writes are never touched, so they
/// never become resident.
#[cfg(target_os = "macos")]
const LARGE_SLOT: Option<(usize, usize)> = Some(((1 << 20) / 4, (2 << 20) / 4 + 1));
#[cfg(not(target_os = "macos"))]
const LARGE_SLOT: Option<(usize, usize)> = None;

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
                slot.2 = match LARGE_SLOT {
                    Some((over, floats)) if need > over => slot.2.max(need).max(floats),
                    _ => slot.2.max(need),
                };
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
        let slot = self.0.get_mut(slot as usize)?;
        let mut buffer = slot.0.take()?;
        if len <= slot.2 {
            // SAFETY: the first `slot.2` floats are written. `fit` wrote them; `put` takes back
            // only a buffer at the address `fit` allocated with at least that capacity, which is
            // that allocation (nothing in the crate shrinks one) or a later `vec!` written up to
            // its capacity. Any bit pattern is an f32. `resize` would clear what the operator
            // overwrites anyway, about 600 MB a RAM++ run.
            unsafe { buffer.set_len(len) };
        } else {
            buffer.resize(len, 0.0);
        }
        Some(buffer)
    }

    /// Puts a returned buffer back in its slot; frees any other.
    pub fn put(&mut self, buffer: Vec<f32>) {
        let at = buffer.as_ptr() as usize;
        if let Some(slot) = self
            .0
            .iter_mut()
            .find(|s| s.1 == at && s.0.is_none() && buffer.capacity() >= s.2)
        {
            slot.0 = Some(buffer);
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
    fn a_request_takes_the_free_slot_let_go_of_last() {
        // a [0, 3] and b [1, 2] make two slots; c [4, 5] fits either and takes a's, freed later.
        let layout = Layout::plan(&[(100, 0, Some(3)), (60, 1, Some(2)), (50, 4, Some(5))]);
        assert_eq!(layout.requests[2], (50, 0));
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
        let at = a.as_ptr();
        slots.put(a);
        let own = slots.take(&mut replay, 4).unwrap();
        assert_eq!(own.len(), 4);
        slots.put(own);
        assert_eq!(slots.0[0].0.as_ref().map(|b| b.as_ptr()), Some(at));
        let mut again = Replay {
            layout,
            next: 0,
            diverged: false,
        };
        assert!(slots.take(&mut again, 9).is_none());
    }
}
