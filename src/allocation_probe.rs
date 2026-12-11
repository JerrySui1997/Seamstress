//! Test-only thread-local accounting around a specifically selected operation.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
thread_local! { static ALLOCATED: Cell<Option<usize>> = const { Cell::new(None) }; }
struct Probe;
#[global_allocator]
static ALLOCATOR: Probe = Probe;
fn record(bytes: usize) {
    let _ = ALLOCATED.try_with(|count| {
        if let Some(current) = count.get() {
            count.set(Some(current.saturating_add(bytes)));
        }
    });
}
// Delegation preserves the System allocator's layout and pointer contracts.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        observe_deallocation(ptr);
        unsafe { System.dealloc(ptr, layout) }
    }
}
pub(crate) fn allocated<T>(operation: impl FnOnce() -> T) -> (T, usize) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ALLOCATED.with(|count| count.set(None));
        }
    }
    ALLOCATED.with(|count| {
        assert!(count.get().is_none());
        count.set(Some(0));
    });
    let _reset = Reset;
    let result = operation();
    (result, ALLOCATED.with(|count| count.get().unwrap()))
}

static WATCH_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
static WATCH_POINTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static WATCH_REPLY: std::sync::Mutex<Option<std::sync::mpsc::Sender<std::thread::ThreadId>>> =
    std::sync::Mutex::new(None);
pub(crate) struct DeallocationWatch {
    receiver: std::sync::mpsc::Receiver<std::thread::ThreadId>,
    _serial: std::sync::MutexGuard<'static, ()>,
}
impl DeallocationWatch {
    pub(crate) fn destroyed_on(&self) -> std::thread::ThreadId {
        self.receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("Watched allocation was not destroyed")
    }
}
impl Drop for DeallocationWatch {
    fn drop(&mut self) {
        WATCH_POINTER.store(0, std::sync::atomic::Ordering::Release);
        WATCH_REPLY.lock().unwrap().take();
    }
}
pub(crate) fn watch_deallocation(pointer: *const u8) -> DeallocationWatch {
    let serial = WATCH_SERIAL
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let (reply, receiver) = std::sync::mpsc::channel();
    *WATCH_REPLY.lock().unwrap() = Some(reply);
    WATCH_POINTER.store(pointer as usize, std::sync::atomic::Ordering::Release);
    DeallocationWatch {
        receiver,
        _serial: serial,
    }
}
fn observe_deallocation(pointer: *mut u8) {
    if pointer as usize != 0
        && WATCH_POINTER
            .compare_exchange(
                pointer as usize,
                0,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    {
        let reply = WATCH_REPLY.lock().unwrap().take();
        if let Some(reply) = reply {
            let _ = reply.send(std::thread::current().id());
        }
    }
}
