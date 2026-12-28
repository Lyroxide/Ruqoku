use std::hint::black_box;
use std::time::{Duration, Instant};

pub fn times<T>(runs: usize, mut work: impl FnMut() -> T) -> Vec<Duration> {
    (0..runs)
        .map(|_| {
            let start = Instant::now();
            let value = work();
            let elapsed = start.elapsed();
            black_box(value);
            elapsed
        })
        .collect()
}
