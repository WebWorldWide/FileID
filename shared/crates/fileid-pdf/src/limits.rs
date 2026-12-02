use std::cell::Cell;
use std::time::{Duration, Instant};

use crate::error::{PdfError, Result};

/// Hard bounds that keep hostile or damaged files from exhausting time or memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    pub max_object_depth: usize,
    pub max_objects: usize,
    pub max_stream_out: usize,
    pub max_doc_out: usize,
    pub max_objstm_cache: usize,
    pub max_pages: usize,
    pub max_ops_per_page: usize,
    pub max_form_depth: usize,
    pub max_file_bytes: usize,
    pub deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_object_depth: 64,
            max_objects: 4_000_000,
            max_stream_out: 64 << 20,
            max_doc_out: 256 << 20,
            max_objstm_cache: 8 << 20,
            max_pages: 200_000,
            max_ops_per_page: 2_000_000,
            max_form_depth: 32,
            max_file_bytes: 512 << 20,
            deadline: Duration::from_secs(20),
        }
    }
}

/// Tracks the wall clock and total decoded bytes of one document against its limits.
#[derive(Debug)]
pub struct Budget {
    started: Instant,
    deadline: Duration,
    decoded: Cell<usize>,
    max_doc_out: usize,
}

impl Budget {
    pub fn new(limits: &Limits) -> Self {
        Self {
            started: Instant::now(),
            deadline: limits.deadline,
            decoded: Cell::new(0),
            max_doc_out: limits.max_doc_out,
        }
    }

    pub fn check_time(&self) -> Result<()> {
        if self.started.elapsed() > self.deadline {
            return Err(PdfError::LimitExceeded("time budget"));
        }
        Ok(())
    }

    pub fn charge_decoded(&self, bytes: usize) -> Result<()> {
        let total = self.decoded.get().saturating_add(bytes);
        if total > self.max_doc_out {
            return Err(PdfError::LimitExceeded("decoded bytes per document"));
        }
        self.decoded.set(total);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_bounded() {
        let l = Limits::default();
        assert_eq!(l.max_object_depth, 64);
        assert!(l.max_stream_out <= l.max_doc_out);
        assert!(l.max_form_depth >= 8);
    }

    #[test]
    fn budget_refuses_more_than_the_document_cap() {
        let limits = Limits {
            max_doc_out: 100,
            ..Limits::default()
        };
        let budget = Budget::new(&limits);
        assert!(budget.charge_decoded(60).is_ok());
        assert_eq!(
            budget.charge_decoded(60),
            Err(PdfError::LimitExceeded("decoded bytes per document"))
        );
    }

    #[test]
    fn budget_expires() {
        let limits = Limits {
            deadline: Duration::ZERO,
            ..Limits::default()
        };
        let budget = Budget::new(&limits);
        std::thread::sleep(Duration::from_millis(2));
        assert!(budget.check_time().is_err());
    }
}
