//! Cooperative cancellation for long operations.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::CoreError;

/// A cloneable flag; all clones observe the same cancellation.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl PartialEq for CancelToken {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for CancelToken {}

/// `Err(Cancelled)` when `token` is set and cancelled.
pub(crate) fn check_cancel(token: &Option<CancelToken>) -> Result<(), CoreError> {
    match token {
        Some(t) if t.is_cancelled() => Err(CoreError::Cancelled),
        _ => Ok(()),
    }
}
