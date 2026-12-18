//! Host sampling runs outside both the dashboard request path and the UI.
use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meter {
    pub latency: Option<u64>,
    pub cpu: Option<u64>,
    pub memory: Option<[u64; 2]>,
    pub gpu: Option<u64>,
    pub vram: Option<[u64; 2]>,
    pub disk: Option<[u64; 2]>,
    pub down: Option<u64>,
    pub up: Option<u64>,
    // Pane id, process-tree CPU in tenths of a core percent and RSS in MiB.
    pub panes: Vec<(String, u64, u64)>,
    pub stamp: u64,
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub fn cpu_delta(old: [u64; 2], new: [u64; 2]) -> Option<u64> {
    let span = new[0].checked_sub(old[0])?;
    let idle = new[1].checked_sub(old[1])?;
    (span > 0).then(|| 100 - ((idle * 100 + span / 2) / span).min(100))
}
#[cfg(target_os = "macos")]
fn ticks() -> [u64; 2] {
    let mut data = [0i32; 4];
    let mut len = libc::HOST_CPU_LOAD_INFO_COUNT;
    // HOST_CPU_LOAD_INFO returns four integer counters (user, system, idle, nice).
    unsafe {
        static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
        #[allow(deprecated)]
        let port = *HOST.get_or_init(|| libc::mach_host_self());
        let rc =
            libc::host_statistics64(port, libc::HOST_CPU_LOAD_INFO, data.as_mut_ptr(), &mut len);

        if rc != 0 || len != 4 {
            return [0, 0];
        }
    }
    [
        data.iter().map(|&n| n as u32 as u64).sum(),
        data[2] as u32 as u64,
    ]
}
#[cfg(not(target_os = "macos"))]
fn ticks() -> [u64; 2] {
    let v = fs::read_to_string("/proc/stat")
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|f| f.parse::<u64>().ok())
        .collect::<Vec<_>>();
    [v.iter().sum(), v.iter().skip(3).take(2).sum()]
}
#[cfg(target_os = "macos")]
fn memory() -> Option<[u64; 2]> {
    // vm_stat reports page counts. Exclude free and inactive reclaimable pages.
    let total = checked(Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]))
        .ok()?
        .parse::<u64>()
        .ok()?
        / 1048576;
    let free = native::available_memory();
    (free > 0).then_some([total.saturating_sub(free), total])
}
#[cfg(not(target_os = "macos"))]
fn memory() -> Option<[u64; 2]> {
    let mem = fs::read_to_string("/proc/meminfo").ok()?;
    let field = |key: &str| {
        mem.lines()
            .find_map(|s| s.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    let total = field("MemTotal:")?;
    Some([
        (total.saturating_sub(field("MemAvailable:")?)) / 1024,
        total / 1024,
    ])
}
fn disk() -> Option<[u64; 2]> {
    let row = checked(Command::new("df").args(["-Pk"]).arg(home())).ok()?;
    let cells = row.lines().last()?.split_whitespace().collect::<Vec<_>>();
    let total = cells.get(1)?.parse::<u64>().ok()?;
    let available = cells.get(3)?.parse::<u64>().ok()?;
    Some([total.saturating_sub(available) / 1024, total / 1024])
}
#[cfg(target_os = "macos")]
fn gpu() -> (Option<u64>, Option<[u64; 2]>) {
    let out =
        checked(Command::new("/usr/sbin/ioreg").args(["-r", "-c", "AGXAccelerator", "-d", "1"]))
            .unwrap_or_default();
    let pct = out
        .split_once("\"Device Utilization %\"=")
        .and_then(|(_, s)| s.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
    (pct, None)
}
#[cfg(not(target_os = "macos"))]
fn gpu() -> (Option<u64>, Option<[u64; 2]>) {
    let Ok(out) = checked(Command::new("timeout").args([
        "2",
        "nvidia-smi",
        "--query-gpu=utilization.gpu,memory.used,memory.total",
        "--format=csv,noheader,nounits",
    ])) else {
        return (None, None);
    };
    let mut values = vec![];
    let mut ram = [0, 0];
    for row in out.lines() {
        let v = row
            .split(',')
            .map(|s| s.trim().parse::<u64>().ok())
            .collect::<Vec<_>>();
        if let [util, Some(used), Some(total)] = v.as_slice() {
            if let Some(u) = util {
                values.push(*u)
            }
            ram[0] += used;
            ram[1] += total;
        }
    }
    (
        (!values.is_empty()).then(|| values.iter().sum::<u64>() / values.len() as u64),
        (ram[1] > 0).then_some(ram),
    )
}
fn resources() -> Vec<(String, u64, u64)> {
    let Ok(list) = checked(hub::tm().args(["list-panes", "-a", "-F", "#{pane_id} #{pane_pid}"]))
    else {
        return vec![];
    };
    if list.is_empty() {
        return vec![];
    }
    let Ok(rows) = checked(
        Command::new("ps")
            .env("LC_ALL", "C")
            .args(["-axo", "pid=,ppid=,rss=,pcpu="]),
    ) else {
        return vec![];
    };
    let mut by_pid = HashMap::new();
    let mut children = HashMap::<u32, Vec<u32>>::new();
    for line in rows.lines() {
        let mut it = line.split_whitespace();
        if let (Some(pid), Some(parent), Some(kb), Some(cpu)) = (
            it.next().and_then(|s| s.parse::<u32>().ok()),
            it.next().and_then(|s| s.parse().ok()),
            it.next().and_then(|s| s.parse::<u64>().ok()),
            it.next().and_then(|s| s.parse::<f64>().ok()),
        ) {
            children.entry(parent).or_default().push(pid);
            by_pid.insert(pid, ((cpu * 10.).round() as u64, kb));
        }
    }
    list.lines()
        .filter_map(|line| {
            let (pane, pid) = line.split_once(' ')?;
            let mut stack = vec![pid.parse::<u32>().ok()?];
            let (mut cpu, mut rss) = (0, 0);
            while let Some(id) = stack.pop() {
                if let Some((c, m)) = by_pid.get(&id) {
                    cpu += c;
                    rss += m;
                }
                if let Some(ids) = children.remove(&id) {
                    stack.extend(ids);
                }
            }
            Some((pane.to_owned(), cpu, rss / 1024))
        })
        .collect()
}
fn network() -> [Option<u64>; 2] {
    ["rx", "tx"].map(|side| {
        fs::read_to_string(format!("/sys/class/net/tailscale0/statistics/{side}_bytes"))
            .ok()?
            .trim()
            .parse()
            .ok()
    })
}
pub struct Sampler(Arc<Mutex<Meter>>);
impl Sampler {
    pub fn start(panes: bool) -> Self {
        let state = Arc::new(Mutex::new(Meter::default()));
        let dest = Arc::downgrade(&state);
        let local = native::active();
        thread::spawn(move || {
            native::at(local, || {
                let (mut prev, mut net, mut then) = (ticks(), network(), Instant::now());
                let mut step = 0;
                let mut m = Meter::default();
                while dest.strong_count() > 0 {
                    let started = Instant::now();
                    if step % 5 == 0 {
                        m.disk = disk();
                        (m.gpu, m.vram) = gpu();
                        if panes {
                            m.panes = resources();
                        }
                    }
                    if step % 2 == 0 {
                        m.memory = memory();
                    }
                    let next = ticks();
                    m.cpu = cpu_delta(prev, next);
                    let bytes = network();
                    let rate = |i: usize| {
                        Some(
                            (bytes[i]?.checked_sub(net[i]?)? as f64
                                / then.elapsed().as_secs_f64().max(0.001))
                                as u64,
                        )
                    };
                    m.down = rate(0);
                    m.up = rate(1);
                    m.stamp = now();
                    (prev, net, then) = (next, bytes, Instant::now());
                    if let Some(shared) = dest.upgrade() {
                        *shared.lock().unwrap() = m.clone();
                    }
                    step += 1;
                    thread::sleep(Duration::from_secs(1).saturating_sub(started.elapsed()));
                }
            })
        });
        Self(state)
    }
    pub fn get(&self) -> Meter {
        self.0.lock().unwrap().clone()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_idle_and_reset_counters() {
        assert_eq!(cpu_delta([200, 100], [300, 141]), Some(59));
        assert_eq!(cpu_delta([1, 1], [1, 1]), None);
        assert_eq!(cpu_delta([300, 141], [10, 5]), None);
    }
}
