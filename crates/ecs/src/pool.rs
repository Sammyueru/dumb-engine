//! A tiny persistent worker pool: one shared job at a time, indices handed out atomically.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::*},
    },
};

type Job = *const (dyn Fn(usize) + Sync);

#[derive(Default)]
struct State {
    job: Option<(JobPtr, usize)>,
    id: u64,
    active: usize,
    quit: bool,
}
#[derive(Clone, Copy)]
struct JobPtr(Job);
// SAFETY: the pointee is Sync and outlives the job (run() waits for every worker).
unsafe impl Send for JobPtr {}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    start: Condvar,
    done: Condvar,
    next: AtomicUsize,
}

pub struct Pool {
    shared: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
    busy: AtomicBool,
}

impl Pool {
    /// `workers` extra threads; `None` picks one less than the number of cores, at most 7.
    pub fn new(workers: Option<usize>) -> Self {
        let n = workers.unwrap_or_else(|| std::thread::available_parallelism().map_or(0, |n| (n.get() - 1).min(7)));
        let shared = Arc::<Shared>::default();
        let threads = (0..n)
            .map(|i| {
                let s = shared.clone();
                std::thread::Builder::new()
                    .name(format!("dumb-worker-{i}"))
                    .stack_size(512 * 1024)
                    .spawn(move || worker(&s))
                    .expect("failed to spawn worker")
            })
            .collect();
        Pool { shared, threads, busy: AtomicBool::new(false) }
    }

    pub fn workers(&self) -> usize {
        self.threads.len()
    }

    /// Calls `f(0..count)` across the pool and the calling thread, returning when all are done.
    pub fn run(&self, count: usize, f: &(dyn Fn(usize) + Sync)) {
        // Nested or tiny jobs run inline.
        if count < 2 || self.threads.is_empty() || self.busy.swap(true, Acquire) {
            (0..count).for_each(f);
            return;
        }
        let s = &*self.shared;
        // Panics are caught here, not only in the worker: when hot-loaded game code calls run(), this
        // closure belongs to the library's copy of std, and only that copy can catch its panics.
        let failed = AtomicBool::new(false);
        let guarded = |i: usize| {
            if !failed.load(Relaxed) && catch_unwind(AssertUnwindSafe(|| f(i))).is_err() {
                failed.store(true, Relaxed);
            }
        };
        let f: &(dyn Fn(usize) + Sync) = &guarded;
        // SAFETY: only the lifetime is erased; this function does not return while workers use it.
        let ptr: Job = unsafe { std::mem::transmute(f as *const (dyn Fn(usize) + Sync)) };
        {
            let mut st = s.state.lock().unwrap();
            s.next.store(0, Relaxed);
            st.job = Some((JobPtr(ptr), count));
            st.id += 1;
        }
        s.start.notify_all();
        drain(s, f, count);
        let mut st = s.state.lock().unwrap();
        st.job = None; // late wakers find nothing
        while st.active > 0 {
            st = s.done.wait(st).unwrap();
        }
        drop(st);
        self.busy.store(false, Release);
        assert!(!failed.load(Relaxed), "a parallel job panicked");
    }
}

fn drain(s: &Shared, f: &(dyn Fn(usize) + Sync), count: usize) {
    loop {
        let i = s.next.fetch_add(1, Relaxed);
        if i >= count {
            return;
        }
        f(i);
    }
}

fn worker(s: &Shared) {
    let mut seen = 0;
    let mut st = s.state.lock().unwrap();
    loop {
        if st.quit {
            return;
        }
        match st.job {
            Some((job, count)) if st.id != seen => {
                seen = st.id;
                st.active += 1;
                drop(st);
                // SAFETY: `active` was raised under the lock while the job was still set, so run()
                // waits for us before the closure goes out of scope.
                drain(s, unsafe { &*job.0 }, count);
                st = s.state.lock().unwrap();
                st.active -= 1;
                if st.active == 0 {
                    s.done.notify_all();
                }
            }
            _ => st = s.start.wait(st).unwrap(),
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().quit = true;
        self.shared.start.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}
