//! [`BusyCall`]: marks the instance busy for the length of one guest call.

/// Marks the bot's thread busy for as long as it lives (one call).
pub(super) struct BusyCall<'a>(&'a crate::instance::Busy);

impl<'a> BusyCall<'a> {
    pub(super) fn enter(busy: &'a crate::instance::Busy) -> Self {
        *busy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(crate::clock::now());
        Self(busy)
    }
}

impl Drop for BusyCall<'_> {
    fn drop(&mut self) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }
}
