//! Port of `es-core/src/AsyncHandle.h`: handle for some asynchronous
//! operation (scraper searches, media downloads).
//!
//! ES's abstract class with protected members becomes a trait plus an
//! [`AsyncHandleBase`] holding `mStatus` / `mError` that implementors embed.

/// `enum AsyncHandleStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AsyncHandleStatus {
    InProgress,
    Error,
    Done,
}

/// The data members of `AsyncHandle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncHandleBase {
    error: String,
    status: AsyncHandleStatus,
}

impl Default for AsyncHandleBase {
    fn default() -> Self {
        Self::new()
    }
}

impl AsyncHandleBase {
    /// `AsyncHandle() : mStatus(ASYNC_IN_PROGRESS)`.
    pub fn new() -> Self {
        Self {
            error: String::new(),
            status: AsyncHandleStatus::InProgress,
        }
    }

    /// `mStatus`, without updating.
    pub fn get_status(&self) -> AsyncHandleStatus {
        self.status
    }

    /// `mError`.
    #[cfg(test)]
    pub fn get_error(&self) -> &str {
        &self.error
    }

    /// `setStatus`.
    pub fn set_status(&mut self, status: AsyncHandleStatus) {
        self.status = status;
    }

    /// `setError`.
    pub fn set_error(&mut self, error: &str) {
        self.set_status(AsyncHandleStatus::Error);
        self.error = error.to_owned();
    }

    /// `getStatusString`: User-friendly string of our current status. Will
    /// return error message if status() == SEARCH_ERROR.
    pub fn get_status_string(&self) -> String {
        match self.status {
            AsyncHandleStatus::InProgress => "in progress".to_owned(),
            AsyncHandleStatus::Error => self.error.clone(),
            AsyncHandleStatus::Done => "done".to_owned(),
            // ES's default case ("something impossible has occured; row,
            // row, fight the power") cannot happen with a Rust enum.
        }
    }
}

/// `class AsyncHandle`.
pub trait AsyncHandle {
    fn base(&self) -> &AsyncHandleBase;
    fn base_mut(&mut self) -> &mut AsyncHandleBase;

    /// `update()` (pure virtual).
    fn update(&mut self);

    /// `status()`: Update and return the latest status.
    fn status(&mut self) -> AsyncHandleStatus {
        self.update();
        self.base().get_status()
    }

    /// `getStatusString()`.
    fn get_status_string(&self) -> String {
        self.base().get_status_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Countdown {
        base: AsyncHandleBase,
        left: u32,
        fail: bool,
    }

    impl AsyncHandle for Countdown {
        fn base(&self) -> &AsyncHandleBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut AsyncHandleBase {
            &mut self.base
        }
        fn update(&mut self) {
            if self.left > 0 {
                self.left -= 1;
                return;
            }
            if self.fail {
                self.base.set_error("boom");
            } else {
                self.base.set_status(AsyncHandleStatus::Done);
            }
        }
    }

    #[test]
    fn status_updates() {
        let mut h = Countdown {
            base: AsyncHandleBase::new(),
            left: 1,
            fail: false,
        };
        assert_eq!(h.get_status_string(), "in progress");
        assert_eq!(h.status(), AsyncHandleStatus::InProgress);
        assert_eq!(h.status(), AsyncHandleStatus::Done);
        assert_eq!(h.get_status_string(), "done");

        let mut h = Countdown {
            base: AsyncHandleBase::default(),
            left: 0,
            fail: true,
        };
        assert_eq!(h.status(), AsyncHandleStatus::Error);
        assert_eq!(h.get_status_string(), "boom");
        assert_eq!(h.base_mut().get_error(), "boom");
    }
}
