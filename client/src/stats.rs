//! Numbers for the performance overlay: FPS of the game in front, CPU, RAM, GPU.
//!
//! - CPU and RAM: sysinfo.
//! - GPU: NVIDIA's own library (nvml.dll, installed with the driver) for load,
//!   temperature, memory and clock; other cards: Windows' GPU counters (load, memory).
//! - FPS: Windows' graphics events (DXGI / Direct3D 9 "present" calls, the way
//!   PresentMon counts frames). Nothing is injected into the game, so it is safe
//!   with anti-cheats. Windows only gives these events to administrators or to
//!   members of "Performance Log Users"; without that, FPS stays empty.

use parking_lot::Mutex;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// frames per second of the window in front (None = not available)
    pub fps: Option<f32>,
    /// average time between frames, ms
    pub frame_ms: Option<f32>,
    /// the last frame times, ms (oldest first), for the little graph
    pub frame_graph: Vec<f32>,
    pub cpu_pct: f32,
    pub cpu_ghz: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub gpu_pct: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub vram_used_gb: Option<f32>,
    pub vram_total_gb: Option<f32>,
    pub gpu_mhz: Option<f32>,
    pub gpu_name: String,
    /// why FPS is missing (shown in Options)
    pub fps_note: String,
}

pub type SharedStats = Arc<Mutex<Stats>>;

/// Starts measuring in the background; `wanted` turns the work on and off.
pub fn start(wanted: Arc<std::sync::atomic::AtomicBool>) -> SharedStats {
    let out: SharedStats = Arc::default();
    let o = out.clone();
    std::thread::Builder::new()
        .name("s2m-stats".into())
        .spawn(move || run(o, wanted))
        .ok();
    out
}

fn run(out: SharedStats, wanted: Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::Ordering;
    let mut sys = match sysinfo::System::new() {
        Ok(s) => s,
        Err(e) => {
            log::warn!("stats: {e}");
            return;
        }
    };
    let nvml = nvml_wrapper::Nvml::init().ok();
    let fps = fps::Counter::start();
    if let Some(note) = fps.note() {
        out.lock().fps_note = note;
    }
    #[cfg(windows)]
    let mut pdh = if nvml.is_none() {
        pdh::Gpu::open()
    } else {
        None
    };
    loop {
        if !wanted.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        sys.refresh_cpu_usage();
        sys.refresh_cpu_frequency();
        sys.refresh_memory();
        let mut s = out.lock().clone();
        s.cpu_pct = sys.global_cpu_usage();
        s.cpu_ghz = sys
            .cpus()
            .first()
            .map(|c| c.frequency() as f32 / 1000.0)
            .unwrap_or(0.0);
        s.ram_used_gb = sys.used_memory() as f32 / 1e9;
        s.ram_total_gb = sys.total_memory() as f32 / 1e9;
        if let Some(n) = &nvml {
            if let Ok(d) = n.device_by_index(0) {
                use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
                s.gpu_pct = d.utilization_rates().ok().map(|u| u.gpu as f32);
                s.gpu_temp = d.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
                if let Ok(m) = d.memory_info() {
                    s.vram_used_gb = Some(m.used as f32 / 1e9);
                    s.vram_total_gb = Some(m.total as f32 / 1e9);
                }
                s.gpu_mhz = d.clock_info(Clock::Graphics).ok().map(|c| c as f32);
                if s.gpu_name.is_empty() {
                    s.gpu_name = d.name().unwrap_or_default();
                }
            }
        }
        #[cfg(windows)]
        if let Some(p) = pdh.as_mut() {
            let (load, vram) = p.read();
            s.gpu_pct = load;
            s.vram_used_gb = vram;
        }
        let (f, ms, graph) = fps.read();
        s.fps = f;
        s.frame_ms = ms;
        s.frame_graph = graph;
        *out.lock() = s;
        std::thread::sleep(Duration::from_millis(500));
    }
}

// ------------------------------------------------------------------ FPS
#[cfg(windows)]
mod fps {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::time::Instant;

    /// DXGI (Direct3D 10/11/12) and Direct3D 9: the providers games present frames through.
    const DXGI: &str = "ca11c036-0102-4a2d-a6ad-f03cfed5d3c9";
    const D3D9: &str = "783aca0a-790e-4d7f-8451-aa850511c6b9";
    const DXGI_PRESENT_START: u16 = 42;
    const DXGI_PRESENT_MPO_START: u16 = 55;
    const D3D9_PRESENT_START: u16 = 1;

    type Presents = Arc<Mutex<HashMap<u32, VecDeque<Instant>>>>;

    pub struct Counter {
        presents: Presents,
        _trace: Option<ferrisetw::trace::UserTrace>,
        note: Option<String>,
    }

    impl Counter {
        pub fn start() -> Self {
            use ferrisetw::provider::Provider;
            use ferrisetw::trace::UserTrace;
            let presents: Presents = Arc::default();
            let mk = |guid: &str, ids: &'static [u16], p: Presents| {
                Provider::by_guid(guid)
                    .add_callback(move |r: &ferrisetw::EventRecord, _: &ferrisetw::schema_locator::SchemaLocator| {
                        if ids.contains(&r.event_id()) {
                            let mut m = p.lock();
                            let q = m.entry(r.process_id()).or_default();
                            q.push_back(Instant::now());
                            while q.len() > 600 {
                                q.pop_front();
                            }
                        }
                    })
                    .build()
            };
            let name = format!("SPEAK2MUCH-fps-{}", std::process::id());
            let trace = UserTrace::new()
                .named(name)
                .enable(mk(
                    DXGI,
                    &[DXGI_PRESENT_START, DXGI_PRESENT_MPO_START],
                    presents.clone(),
                ))
                .enable(mk(D3D9, &[D3D9_PRESENT_START], presents.clone()))
                .start_and_process();
            match trace {
                Ok(t) => Self {
                    presents,
                    _trace: Some(t),
                    note: None,
                },
                Err(e) => {
                    log::info!("fps: no graphics events ({e:?})");
                    Self {
                        presents,
                        _trace: None,
                        note: Some(
                            "FPS needs SPEAK2MUCH to run as administrator, or your Windows user in the \"Performance Log Users\" group (then sign out and in)."
                                .into(),
                        ),
                    }
                }
            }
        }

        pub fn note(&self) -> Option<String> {
            self.note.clone()
        }

        /// (fps, average frame time ms, last frame times) of the window in front.
        pub fn read(&self) -> (Option<f32>, Option<f32>, Vec<f32>) {
            if self._trace.is_none() {
                return (None, None, vec![]);
            }
            let pid = front_pid();
            let now = Instant::now();
            let mut m = self.presents.lock();
            m.retain(|_, q| {
                q.back()
                    .map(|t| now - *t < Duration::from_secs(5))
                    .unwrap_or(false)
            });
            let Some(q) = m.get(&pid) else {
                return (None, None, vec![]);
            };
            let recent: Vec<&Instant> = q
                .iter()
                .filter(|t| now - **t < Duration::from_secs(1))
                .collect();
            let fps = recent.len() as f32;
            let times: Vec<f32> = q
                .iter()
                .zip(q.iter().skip(1))
                .map(|(a, b)| (*b - *a).as_secs_f32() * 1000.0)
                .collect();
            let graph: Vec<f32> = times.iter().rev().take(60).rev().copied().collect();
            let avg = if graph.is_empty() {
                None
            } else {
                Some(graph.iter().sum::<f32>() / graph.len() as f32)
            };
            (if fps > 0.0 { Some(fps) } else { None }, avg, graph)
        }
    }

    fn front_pid() -> u32 {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };
        unsafe {
            let w = GetForegroundWindow();
            let mut pid = 0u32;
            if !w.is_null() {
                GetWindowThreadProcessId(w, &mut pid);
            }
            pid
        }
    }
}

#[cfg(not(windows))]
mod fps {
    pub struct Counter;
    impl Counter {
        pub fn start() -> Self {
            Counter
        }
        pub fn note(&self) -> Option<String> {
            Some("FPS is measured on Windows only.".into())
        }
        pub fn read(&self) -> (Option<f32>, Option<f32>, Vec<f32>) {
            (None, None, vec![])
        }
    }
}

// ------------------------------------------------------------------ other GPUs (Windows counters)
#[cfg(windows)]
mod pdh {
    use windows_sys::Win32::System::Performance::*;
    // windows-sys 0.59 passes PDH query and counter handles as plain isize
    #[allow(non_camel_case_types)]
    type PDH_HQUERY = isize;
    #[allow(non_camel_case_types)]
    type PDH_HCOUNTER = isize;

    pub struct Gpu {
        query: PDH_HQUERY,
        load: Option<PDH_HCOUNTER>,
        vram: Option<PDH_HCOUNTER>,
    }

    // the handles are used from the stats thread only
    unsafe impl Send for Gpu {}

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    impl Gpu {
        pub fn open() -> Option<Self> {
            unsafe {
                let mut q: PDH_HQUERY = std::mem::zeroed();
                if PdhOpenQueryW(std::ptr::null(), 0, &mut q) != 0 {
                    return None;
                }
                let add = |path: &str| -> Option<PDH_HCOUNTER> {
                    let mut c: PDH_HCOUNTER = std::mem::zeroed();
                    (PdhAddEnglishCounterW(q, w(path).as_ptr(), 0, &mut c) == 0).then_some(c)
                };
                let load = add("\\GPU Engine(*engtype_3D)\\Utilization Percentage");
                let vram = add("\\GPU Adapter Memory(*)\\Dedicated Usage");
                if load.is_none() && vram.is_none() {
                    PdhCloseQuery(q);
                    return None;
                }
                PdhCollectQueryData(q);
                Some(Self {
                    query: q,
                    load,
                    vram,
                })
            }
        }

        /// (load %, dedicated memory in use GB)
        pub fn read(&mut self) -> (Option<f32>, Option<f32>) {
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return (None, None);
                }
                let sum = |c: Option<PDH_HCOUNTER>| -> Option<f64> {
                    let c = c?;
                    let mut size: u32 = 0;
                    let mut count: u32 = 0;
                    PdhGetFormattedCounterArrayW(
                        c,
                        PDH_FMT_DOUBLE,
                        &mut size,
                        &mut count,
                        std::ptr::null_mut(),
                    );
                    if size == 0 {
                        return None;
                    }
                    let mut buf = vec![0u64; (size as usize + 7) / 8];
                    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                    if PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, items)
                        != 0
                    {
                        return None;
                    }
                    let mut total = 0.0;
                    for i in 0..count as usize {
                        total += (*items.add(i)).FmtValue.Anonymous.doubleValue;
                    }
                    Some(total)
                };
                (
                    sum(self.load).map(|v| v.min(100.0) as f32),
                    sum(self.vram).map(|v| (v / 1e9) as f32),
                )
            }
        }
    }

    impl Drop for Gpu {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}
