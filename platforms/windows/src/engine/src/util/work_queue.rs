use std::sync::{Arc, Mutex, PoisonError};

/// Hands each item, with its position, to whichever worker thread asks next.
pub(crate) struct WorkQueue<T> {
    items: Mutex<std::iter::Enumerate<std::vec::IntoIter<T>>>,
}

impl<T> WorkQueue<T> {
    pub(crate) fn new(items: Vec<T>) -> Arc<Self> {
        Arc::new(Self { items: Mutex::new(items.into_iter().enumerate()) })
    }

    pub(crate) fn next(&self) -> Option<(usize, T)> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner).next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_goes_to_exactly_one_worker_with_its_position() {
        let queue = WorkQueue::new((0..10_000usize).map(|i| i * 3).collect());
        let (tx, rx) = std::sync::mpsc::channel();
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let queue = queue.clone();
                let tx = tx.clone();
                std::thread::spawn(move || {
                    while let Some((index, item)) = queue.next() {
                        tx.send((index, item)).unwrap();
                    }
                })
            })
            .collect();
        drop(tx);
        let mut seen = vec![false; 10_000];
        for (index, item) in rx {
            assert_eq!(item, index * 3);
            assert!(!std::mem::replace(&mut seen[index], true), "item {index} handed out twice");
        }
        for worker in workers {
            worker.join().unwrap();
        }
        assert!(seen.iter().all(|&s| s));
        assert!(queue.next().is_none());
    }

    #[test]
    fn empty_queue_yields_nothing() {
        assert!(WorkQueue::<u8>::new(Vec::new()).next().is_none());
    }
}
