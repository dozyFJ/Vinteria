//! Helpers for the audio thread: the plugins of different tracks play at the same time on the other cores.
//!
//! The audio thread hands out jobs by number (an atomic counter), plays some of them itself and waits for the
//! rest. Workers sleep between blocks (parked) and run at the audio thread's priority while they work. Nothing
//! here allocates or locks once the helpers are started.

use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::Thread;

/// one block's work: `run(ctx, k)` for every k below `count`
#[derive(Clone, Copy)]
struct Job {
    run: unsafe fn(*const (), usize),
    ctx: *const (),
    count: usize,
    /// the caller's floating-point mode (flush denormals to zero or not): helpers compute with the same, so a job
    /// gives the same numbers on whichever thread it runs
    mxcsr: u32,
}

#[cfg(target_arch = "x86_64")]
#[inline]
fn get_mxcsr() -> u32 {
    let mut mode: u32 = 0;
    unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut mode, options(nostack)) };
    mode
}
#[cfg(target_arch = "x86_64")]
#[inline]
fn set_mxcsr(mode: u32) {
    unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &mode, options(nostack, readonly)) };
}
#[cfg(not(target_arch = "x86_64"))]
fn get_mxcsr() -> u32 { 0 }
#[cfg(not(target_arch = "x86_64"))]
fn set_mxcsr(_: u32) {}

struct Shared {
    job: AtomicPtr<Job>,
    /// next job number to take
    next: AtomicUsize,
    /// jobs finished in this block
    done: AtomicUsize,
    /// helpers that are inside a block right now
    inside: AtomicUsize,
    stop: AtomicBool,
}

pub struct Pool {
    shared: Arc<Shared>,
    workers: Vec<Thread>,
}

#[cfg(windows)]
fn raise_priority() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetThreadPriority(h: isize, p: i32) -> i32;
        fn GetCurrentThread() -> isize;
    }
    unsafe {
        SetThreadPriority(GetCurrentThread(), 15); // TIME_CRITICAL, like the audio thread
    }
}
#[cfg(not(windows))]
fn raise_priority() {}

/// take jobs until there are none left
unsafe fn work(shared: &Shared, job: &Job) {
    loop {
        let k = shared.next.fetch_add(1, Ordering::AcqRel);
        if k >= job.count {
            break;
        }
        (job.run)(job.ctx, k);
        shared.done.fetch_add(1, Ordering::AcqRel);
    }
}

impl Pool {
    /// `helpers` threads besides the audio thread itself
    pub fn new(helpers: usize) -> Pool {
        // one core always stays free for the interface: the audio thread and the helpers run time-critical, and at
        // full load (over 100%) they would otherwise take every core and the window would freeze
        let cores = std::thread::available_parallelism().map(|c| c.get()).unwrap_or(1);
        let helpers = if cores >= 4 { helpers.min(cores - 2) } else { helpers };
        let shared = Arc::new(Shared {
            job: AtomicPtr::new(std::ptr::null_mut()),
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            inside: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
        });
        let workers = (0..helpers)
            .filter_map(|i| {
                let shared = Arc::clone(&shared);
                std::thread::Builder::new()
                    .name(format!("winteria-plugins-{i}"))
                    .spawn(move || {
                        raise_priority();
                        super::mark_audio_thread();
                        while !shared.stop.load(Ordering::Acquire) {
                            shared.inside.fetch_add(1, Ordering::AcqRel);
                            let job = shared.job.load(Ordering::Acquire);
                            if !job.is_null() {
                                let job = unsafe { &*job };
                                let own = get_mxcsr();
                                if own != job.mxcsr { set_mxcsr(job.mxcsr); }
                                unsafe { work(&shared, job) };
                                if own != job.mxcsr { set_mxcsr(own); }
                            }
                            shared.inside.fetch_sub(1, Ordering::AcqRel);
                            std::thread::park();
                        }
                    })
                    .ok()
                    .map(|h| h.thread().clone())
            })
            .collect();
        Pool { shared, workers }
    }

    pub fn helpers(&self) -> usize {
        self.workers.len()
    }

    /// Run `run(ctx, k)` for k in 0..count, spread over the audio thread and the helpers; returns when all are done.
    /// `ctx` must stay valid until then and the jobs must not touch the same data.
    pub fn run(&self, count: usize, ctx: *const (), run: unsafe fn(*const (), usize)) {
        if count == 0 {
            return;
        }
        let s = &*self.shared;
        let mut job = Job { run, ctx, count, mxcsr: get_mxcsr() };
        // a helper still finishing the last block must be out before the counters are reset
        let mut spins = 0u32;
        while s.inside.load(Ordering::Acquire) > 0 && spins < 20_000 {
            std::hint::spin_loop();
            spins += 1;
        }
        s.next.store(0, Ordering::Release);
        s.done.store(0, Ordering::Release);
        s.job.store(&mut job, Ordering::Release);
        if count > 1 {
            for w in self.workers.iter().take(count - 1) {
                w.unpark();
            }
        }
        unsafe { work(s, &job) };
        // wait for the helpers' jobs
        while s.done.load(Ordering::Acquire) < count {
            std::hint::spin_loop();
        }
        s.job.store(std::ptr::null_mut(), Ordering::Release);
        // `job` lives on this stack: no helper may still read it
        while s.inside.load(Ordering::Acquire) > 0 {
            // the jobs are all taken: a helper only checks the counter and leaves
            std::hint::spin_loop();
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        for w in &self.workers {
            w.unpark();
        }
    }
}
