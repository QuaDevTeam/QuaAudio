//! Zero-dependency scoped multi-core parallel executor for QuaAudio.
//!
//! Uses a lightweight persistent worker pool on native targets (`#[cfg(not(target_arch = "wasm32"))]`)
//! to avoid OS thread-spawn overhead on short decode/encode bursts, while remaining 100% deadlock-free
//! under nested parallelism and concurrent external callers. On `wasm32`, every combinator compiles
//! cleanly to a zero-overhead sequential loop.

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::any::Any;
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::panic::{self, AssertUnwindSafe};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    use std::thread;

    thread_local! {
        static IN_WORKER: Cell<bool> = const { Cell::new(false) };
    }

    struct WorkerGuard;
    impl Drop for WorkerGuard {
        fn drop(&mut self) {
            IN_WORKER.set(false);
        }
    }

    struct Job {
        next: AtomicUsize,
        count: usize,
        active: Mutex<usize>,
        done_cv: Condvar,
        func: *const (),
        invoke: unsafe fn(*const (), usize),
        panic: Mutex<Option<Box<dyn Any + Send>>>,
    }

    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    #[derive(Clone, Copy)]
    struct JobPtr(*const Job);
    unsafe impl Send for JobPtr {}

    struct SharedPool {
        num_workers: usize,
        queue: Mutex<VecDeque<JobPtr>>,
        cv: Condvar,
    }

    fn shared_pool() -> &'static std::sync::Arc<SharedPool> {
        static POOL: OnceLock<std::sync::Arc<SharedPool>> = OnceLock::new();
        POOL.get_or_init(|| {
            let hw = thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1);
            let num_workers = hw.saturating_sub(1).min(15);
            let pool = std::sync::Arc::new(SharedPool {
                num_workers,
                queue: Mutex::new(VecDeque::new()),
                cv: Condvar::new(),
            });
            for w in 0..num_workers {
                let p = std::sync::Arc::clone(&pool);
                let _ = thread::Builder::new()
                    .name(format!("quaaudio-w{w}"))
                    .spawn(move || worker_loop(p));
            }
            pool
        })
    }

    fn worker_loop(pool: std::sync::Arc<SharedPool>) {
        loop {
            let (job_ptr, first_idx) = {
                let mut q = pool.queue.lock().unwrap();
                loop {
                    if let Some(&jp) = q.front() {
                        let job = unsafe { &*jp.0 };
                        let idx = job.next.fetch_add(1, Ordering::Relaxed);
                        if idx < job.count {
                            // Register as active BEFORE releasing queue lock so caller cannot drop Job.
                            let mut act = job.active.lock().unwrap();
                            *act += 1;
                            drop(act);
                            break (jp, idx);
                        } else {
                            q.pop_front();
                            continue;
                        }
                    }
                    q = pool.cv.wait(q).unwrap();
                }
            };

            let job = unsafe { &*job_ptr.0 };
            IN_WORKER.set(true);
            let _guard = WorkerGuard;

            let mut idx = first_idx;
            loop {
                let res = panic::catch_unwind(AssertUnwindSafe(|| unsafe {
                    (job.invoke)(job.func, idx);
                }));
                if let Err(err) = res {
                    let mut p = job.panic.lock().unwrap();
                    if p.is_none() {
                        *p = Some(err);
                    }
                }
                idx = job.next.fetch_add(1, Ordering::Relaxed);
                if idx >= job.count {
                    break;
                }
            }

            drop(_guard);

            // Last touch of `job`: decrement active under `job.active` lock and notify while held.
            let mut act = job.active.lock().unwrap();
            *act -= 1;
            if *act == 0 {
                job.done_cv.notify_one();
            }
            drop(act);
        }
    }

    #[allow(dead_code)]
    pub fn max_threads() -> usize {
        shared_pool().num_workers + 1
    }

    #[inline]
    pub fn par_for<F: Fn(usize) + Sync>(count: usize, f: F) {
        if count <= 1 || IN_WORKER.get() {
            for i in 0..count {
                f(i);
            }
            return;
        }
        let pool = shared_pool();
        if pool.num_workers == 0 {
            for i in 0..count {
                f(i);
            }
            return;
        }

        unsafe fn invoke_fn<F: Fn(usize) + Sync>(ptr: *const (), idx: usize) {
            let f = &*(ptr as *const F);
            f(idx);
        }

        let job = Job {
            next: AtomicUsize::new(0),
            count,
            active: Mutex::new(0),
            done_cv: Condvar::new(),
            func: (&f as *const F) as *const (),
            invoke: invoke_fn::<F>,
            panic: Mutex::new(None),
        };
        let jp = JobPtr(&job as *const Job);

        {
            let mut q = pool.queue.lock().unwrap();
            q.push_back(jp);
        }
        let wake = (count - 1).min(pool.num_workers);
        if wake >= pool.num_workers {
            pool.cv.notify_all();
        } else {
            for _ in 0..wake {
                pool.cv.notify_one();
            }
        }

        // Caller participates directly so work starts with zero latency.
        let mut caller_panic: Option<Box<dyn Any + Send>> = None;
        loop {
            let idx = job.next.fetch_add(1, Ordering::Relaxed);
            if idx >= count {
                break;
            }
            if let Err(err) = panic::catch_unwind(AssertUnwindSafe(|| f(idx))) {
                if caller_panic.is_none() {
                    caller_panic = Some(err);
                }
            }
        }

        // Remove job from global queue if still present so no new worker can attach.
        {
            let mut q = pool.queue.lock().unwrap();
            if let Some(pos) = q.iter().position(|x| x.0 == jp.0) {
                q.remove(pos);
            }
        }

        // Wait until every active worker has finished and released `job.active`.
        {
            let mut act = job.active.lock().unwrap();
            while *act > 0 {
                act = job.done_cv.wait(act).unwrap();
            }
        }

        if let Some(err) = caller_panic {
            panic::resume_unwind(err);
        }
        if let Some(err) = job.panic.into_inner().unwrap() {
            panic::resume_unwind(err);
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    #[allow(dead_code)]
    #[inline]
    pub fn max_threads() -> usize {
        1
    }

    #[inline]
    pub fn par_for<F: Fn(usize) + Sync>(count: usize, f: F) {
        for i in 0..count {
            f(i);
        }
    }
}

pub use imp::par_for;

/// Execute `f(i, &mut slice[i])` in parallel across all elements of `slice`.
pub fn par_for_each_mut<T: Send, F: Fn(usize, &mut T) + Sync>(slice: &mut [T], f: F) {
    let n = slice.len();
    if n <= 1 {
        for (i, item) in slice.iter_mut().enumerate() {
            f(i, item);
        }
        return;
    }
    struct SyncMutPtr<T>(*mut T);
    unsafe impl<T: Send> Sync for SyncMutPtr<T> {}
    let base = SyncMutPtr(slice.as_mut_ptr());
    par_for(n, |i| unsafe {
        let _ = &base;
        f(i, &mut *base.0.add(i));
    });
}

/// Map `0..count` in parallel into an ordered `Vec<R>`.
pub fn par_collect<R: Send, F: Fn(usize) -> R + Sync>(count: usize, f: F) -> Vec<R> {
    if count <= 1 {
        return (0..count).map(f).collect();
    }
    let mut slots: Vec<Option<R>> = (0..count).map(|_| None).collect();
    par_for_each_mut(&mut slots, |i, slot| {
        *slot = Some(f(i));
    });
    slots.into_iter().map(|s| s.unwrap()).collect()
}

/// Execute `f` over disjoint mutable chunks of `slice` in parallel.
#[allow(dead_code)]
pub fn par_for_chunks_mut<T: Send, F: Fn(usize, &mut [T]) + Sync>(
    slice: &mut [T],
    chunk_len: usize,
    f: F,
) {
    let total = slice.len();
    if total == 0 || chunk_len == 0 {
        return;
    }
    let num_chunks = (total + chunk_len - 1) / chunk_len;
    if num_chunks <= 1 {
        f(0, slice);
        return;
    }
    struct SyncMutPtr<T>(*mut T);
    unsafe impl<T: Send> Sync for SyncMutPtr<T> {}
    let base = SyncMutPtr(slice.as_mut_ptr());
    par_for(num_chunks, |c| unsafe {
        let start = c * chunk_len;
        let len = (total - start).min(chunk_len);
        let _ = &base;
        let chunk = std::slice::from_raw_parts_mut(base.0.add(start), len);
        f(c, chunk);
    });
}

/// Run two independent closures in parallel and return both results.
#[allow(dead_code)]
pub fn par_join<A: Send, B: Send, FA: FnOnce() -> A + Send, FB: FnOnce() -> B + Send>(
    fa: FA,
    fb: FB,
) -> (A, B) {
    struct Slot<T>(std::cell::UnsafeCell<T>);
    unsafe impl<T: Send> Sync for Slot<T> {}
    impl<T> Slot<T> {
        #[inline]
        fn get(&self) -> *mut T {
            self.0.get()
        }
    }
    let wa = Slot(std::cell::UnsafeCell::new((Some(fa), Option::<A>::None)));
    let wb = Slot(std::cell::UnsafeCell::new((Some(fb), Option::<B>::None)));
    par_for(2, |idx| unsafe {
        if idx == 0 {
            let (f, r) = &mut *wa.get();
            *r = Some((f.take().unwrap())());
        } else {
            let (f, r) = &mut *wb.get();
            *r = Some((f.take().unwrap())());
        }
    });
    (wa.0.into_inner().1.unwrap(), wb.0.into_inner().1.unwrap())
}

/// Run three independent closures in parallel and return all three results.
pub fn par_join3<
    A: Send,
    B: Send,
    C: Send,
    FA: FnOnce() -> A + Send,
    FB: FnOnce() -> B + Send,
    FC: FnOnce() -> C + Send,
>(
    fa: FA,
    fb: FB,
    fc: FC,
) -> (A, B, C) {
    struct Slot<T>(std::cell::UnsafeCell<T>);
    unsafe impl<T: Send> Sync for Slot<T> {}
    impl<T> Slot<T> {
        #[inline]
        fn get(&self) -> *mut T {
            self.0.get()
        }
    }
    let wa = Slot(std::cell::UnsafeCell::new((Some(fa), Option::<A>::None)));
    let wb = Slot(std::cell::UnsafeCell::new((Some(fb), Option::<B>::None)));
    let wc = Slot(std::cell::UnsafeCell::new((Some(fc), Option::<C>::None)));
    par_for(3, |idx| unsafe {
        match idx {
            0 => {
                let (f, r) = &mut *wa.get();
                *r = Some((f.take().unwrap())());
            }
            1 => {
                let (f, r) = &mut *wb.get();
                *r = Some((f.take().unwrap())());
            }
            _ => {
                let (f, r) = &mut *wc.get();
                *r = Some((f.take().unwrap())());
            }
        }
    });
    (
        wa.0.into_inner().1.unwrap(),
        wb.0.into_inner().1.unwrap(),
        wc.0.into_inner().1.unwrap(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_combinators_handle_nested_calls_and_exact_ordering() {
        let out = par_collect(32, |i| {
            // Nested par_collect must run inline without deadlocking
            let inner = par_collect(4, |j| i * 10 + j);
            inner.into_iter().sum::<usize>()
        });
        for (i, &v) in out.iter().enumerate() {
            assert_eq!(v, 40 * i + 6);
        }
        let (a, b, c) = par_join3(|| 11, || 22, || 33);
        assert_eq!((a, b, c), (11, 22, 33));
    }
}
