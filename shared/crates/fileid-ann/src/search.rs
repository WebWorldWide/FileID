use crate::{Index, MinHeap, NONE, distance, pack, unpack};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Working memory for searches, reused across queries so each one costs no allocation and no clearing of a visited set
/// sized to the index. One per thread.
#[derive(Default)]
pub struct Scratch {
    seen: Vec<u32>,
    epoch: u32,
    frontier: MinHeap,
    best: BinaryHeap<u64>,
    found: Vec<u64>,
}

impl Scratch {
    fn begin(&mut self, nodes: usize) {
        if self.seen.len() < nodes {
            self.seen.resize(nodes, 0);
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.seen.fill(0);
            self.epoch = 1;
        }
        self.frontier.clear();
        self.best.clear();
    }

    fn first_visit(&mut self, node: u32) -> bool {
        let slot = &mut self.seen[node as usize];
        let fresh = *slot != self.epoch;
        *slot = self.epoch;
        fresh
    }
}

impl Index {
    /// Best-first search of one layer. `nearest` holds the entry points on the way in and the `ef` closest nodes found,
    /// nearest first, on the way out.
    pub(crate) fn search_layer(
        &self,
        query: &[f32],
        nearest: &mut Vec<(f32, u32)>,
        ef: usize,
        layer: usize,
        scratch: &mut Scratch,
    ) {
        scratch.begin(self.len());
        for &(distance, id) in nearest.iter() {
            if scratch.first_visit(id) {
                scratch.frontier.push(Reverse(pack(distance, id)));
                scratch.best.push(pack(distance, id));
            }
        }
        while let Some(Reverse(key)) = scratch.frontier.pop() {
            let (closest, node) = unpack(key);
            if scratch.best.len() >= ef && scratch.best.peek().is_some_and(|&worst| closest > unpack(worst).0) {
                break;
            }
            for &next in self.neighbours(node, layer) {
                if next == NONE {
                    break;
                }
                if !scratch.first_visit(next) {
                    continue;
                }
                let distance = distance::squared_l2(query, self.vector(next as usize));
                let key = pack(distance, next);
                if scratch.best.len() < ef || scratch.best.peek().is_some_and(|&worst| key < worst) {
                    scratch.frontier.push(Reverse(key));
                    scratch.best.push(key);
                    if scratch.best.len() > ef {
                        scratch.best.pop();
                    }
                }
            }
        }
        nearest.clear();
        scratch.found.clear();
        scratch.found.extend(scratch.best.drain());
        scratch.found.sort_unstable();
        nearest.extend(scratch.found.iter().copied().map(unpack));
    }
}
