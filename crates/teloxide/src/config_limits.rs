//! Pure admission rules for queue and polling configuration.

pub(crate) const fn worker_queue_size_valid(size: usize, max_permits: usize) -> bool {
    size != 0 && size <= max_permits
}

pub(crate) const fn polling_limit_valid(limit: u8) -> bool {
    limit != 0 && limit <= 100
}

pub(crate) const fn polling_timeout_valid(seconds: u64) -> bool {
    seconds <= u32::MAX as u64
}
