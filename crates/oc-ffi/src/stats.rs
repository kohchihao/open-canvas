//! Rolling frame and latency statistics.

#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct FrameStats {
    pub frames: u64,
    /// CPU time of `render()` (scene build + vello encode + submit + present), without waiting
    /// for a drawable, ms.
    pub cpu_avg_ms: f64,
    pub cpu_p95_ms: f64,
    /// Time blocked in `nextDrawable` (back-pressure from the display), ms.
    pub acquire_avg_ms: f64,
    /// CPU time plus waiting for the GPU to finish (only filled when GPU wait is on), ms.
    pub gpu_avg_ms: f64,
    pub gpu_p95_ms: f64,
    /// Time spent building the frame's vello scene, ms.
    pub build_avg_ms: f64,
    /// Input event timestamp -> frame submitted, ms (pen/rectangle input only).
    pub latency_submit_avg_ms: f64,
    pub latency_submit_p95_ms: f64,
    /// Input event timestamp -> display link target time of that frame, ms.
    pub latency_display_avg_ms: f64,
    pub latency_display_p95_ms: f64,
    pub latency_samples: u64,
}

#[derive(Default)]
pub struct Recorder {
    cpu: Vec<f64>,
    acquire: Vec<f64>,
    gpu: Vec<f64>,
    build: Vec<f64>,
    lat_submit: Vec<f64>,
    lat_display: Vec<f64>,
}

const CAP: usize = 20_000;

fn push(v: &mut Vec<f64>, x: f64) {
    if v.len() < CAP {
        v.push(x);
    }
}

fn avg(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn p95(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    s[((s.len() as f64 * 0.95).ceil() as usize).saturating_sub(1).min(s.len() - 1)]
}

impl Recorder {
    pub fn frame(&mut self, cpu_ms: f64, acquire_ms: f64, gpu_ms: Option<f64>, build_ms: f64) {
        push(&mut self.cpu, cpu_ms);
        push(&mut self.acquire, acquire_ms);
        if let Some(g) = gpu_ms {
            push(&mut self.gpu, g);
        }
        push(&mut self.build, build_ms);
    }

    pub fn latency(&mut self, submit_ms: f64, display_ms: f64) {
        push(&mut self.lat_submit, submit_ms);
        push(&mut self.lat_display, display_ms);
    }

    pub fn summary(&self) -> FrameStats {
        FrameStats {
            frames: self.cpu.len() as u64,
            cpu_avg_ms: avg(&self.cpu),
            cpu_p95_ms: p95(&self.cpu),
            acquire_avg_ms: avg(&self.acquire),
            gpu_avg_ms: avg(&self.gpu),
            gpu_p95_ms: p95(&self.gpu),
            build_avg_ms: avg(&self.build),
            latency_submit_avg_ms: avg(&self.lat_submit),
            latency_submit_p95_ms: p95(&self.lat_submit),
            latency_display_avg_ms: avg(&self.lat_display),
            latency_display_p95_ms: p95(&self.lat_display),
            latency_samples: self.lat_submit.len() as u64,
        }
    }
}
