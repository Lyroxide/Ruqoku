use std::time::Duration;

#[path = "system.rs"]
mod system;
pub use system::{rss_mb, stress_project_path};

pub fn report(name: &str, samples: &[Duration]) {
    let mut sorted = samples.to_vec();
    sorted.sort();
    let ms = |q: f64| {
        let d = sorted[((sorted.len() - 1) as f64 * q).round() as usize];
        format!("{:>8.2} ms", d.as_secs_f64() * 1000.0)
    };
    let (rss, hwm) = rss_mb();
    println!("  {name:<54} p50={}  p95={}  max={}  RSS={rss:>6.1}MB  HWM={hwm:>6.1}MB", ms(0.5), ms(0.95), ms(1.0),);
}
