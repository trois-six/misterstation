//! Port of `es-core/src/utils/ThreadPool.{h,cpp}`.
//! TODO: bodies not ported yet; signatures are the contract.

pub type WorkFunction = Box<dyn FnOnce() + Send + 'static>;

/// `Utils::ThreadPool`.
pub struct ThreadPool {}

impl ThreadPool {
    pub fn new() -> Self {
        todo!()
    }
    pub fn queue_work_item(&self, _work: WorkFunction) {
        todo!()
    }
    pub fn wait(&self) {
        todo!()
    }
    /// `wait(work, delay = 50)`: calls `work` every `delay` ms while waiting.
    pub fn wait_with(&self, _work: &mut dyn FnMut(), _delay: i32) {
        todo!()
    }
}
