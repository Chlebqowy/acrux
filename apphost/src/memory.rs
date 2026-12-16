//! Keeps glibc from holding on to freed memory. Every thread that allocates gets a heap of its
//! own (up to 8 per core), and what a worker thread frees stays in that heap: an Acrux left open
//! for an hour held 800 MB that way. Other systems' allocators share their heaps; nothing to do.

/// At most two heaps for the whole process. Call before any thread starts.
pub fn limit_heaps() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `mallopt` takes two plain integers and only changes allocator settings.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

/// Returns freed memory to the system, after work that used a lot for a moment.
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `malloc_trim` locks each heap itself and only releases pages nobody uses.
    unsafe {
        libc::malloc_trim(0);
    }
}
