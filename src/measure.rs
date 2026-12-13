//! The names of the built-in measures as a record writes them. The crate
//! documentation (Threads, Memory) defines what each one counts.

/// Scope instances on any thread.
pub const CALLS: &str = "calls";
/// Time in ns of the instances on threads entered through a context.
pub const WALL: &str = "wall";
/// Time in ns of the instances on threads entered through a handle.
pub const BUSY: &str = "busy";
/// The part of [`CALLS`] on threads entered through a handle.
pub const WORKER_CALLS: &str = "worker_calls";
/// Time in ns of the handle guards entered at the node.
pub const POOL: &str = "pool";
/// The number of handle guards entered at the node.
pub const TASKS: &str = "tasks";
/// Bytes allocated inside the node's instances (feature `alloc`).
pub const BYTES: &str = "bytes";
/// Allocations inside the node's instances (feature `alloc`).
pub const ALLOCS: &str = "allocs";
/// Bytes freed inside the node's instances (feature `alloc`).
pub const FREED: &str = "freed";
/// The high-water mark of a thread's live bytes inside the node's instances,
/// merged by maximum (feature `alloc`).
pub const PEAK: &str = "peak";
