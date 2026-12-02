//! System-wide and per-core CPU usage, from the kernel's per-core tick counters.

use crate::sys;
use libc::{CPU_STATE_IDLE, CPU_STATE_NICE, CPU_STATE_SYSTEM, CPU_STATE_USER};

type Ticks = [u32; libc::CPU_STATE_MAX as usize];

pub struct CpuUsage {
    /// Share of total capacity, 0.0 to 1.0. `nice` time counts as user time.
    pub user: f64,
    pub system: f64,
    /// Busy share per logical core, in kernel order (efficiency cores first on Apple Silicon).
    pub cores: Vec<f64>,
    pub load_average: [f64; 3],
}

/// A share of 0.0 to 1.0 as a whole percent.
pub fn whole_percent(fraction: f64) -> u32 {
    (fraction * 100.0).round() as u32
}

/// The figures every surface shows, rounded once so they add up: system and user are rounded
/// separately, the total is their sum and idle is what's left.
pub struct Percents {
    pub system: u32,
    pub user: u32,
    pub total: u32,
    pub idle: u32,
}

impl CpuUsage {
    pub fn percents(&self) -> Percents {
        let (system, user) = (whole_percent(self.system), whole_percent(self.user));
        let total = system + user;
        Percents {
            system,
            user,
            total,
            idle: 100u32.saturating_sub(total),
        }
    }

    /// Average busy share of the (efficiency, performance) cores.
    pub fn by_kind(&self, efficiency_cores: usize) -> (f64, f64) {
        let (efficiency, performance) = self.cores.split_at(efficiency_cores.min(self.cores.len()));
        let average = |cores: &[f64]| match cores.len() {
            0 => 0.0,
            n => cores.iter().sum::<f64>() / n as f64,
        };
        (average(efficiency), average(performance))
    }
}

/// Turns the kernel's ever-increasing tick counters into usage between two calls.
pub struct CpuSampler {
    previous: Vec<Ticks>,
}

impl CpuSampler {
    pub fn new() -> Self {
        Self {
            previous: read_ticks(),
        }
    }

    /// Usage since the previous call, or `None` if no ticks have elapsed yet.
    pub fn sample(&mut self) -> Option<CpuUsage> {
        let previous = std::mem::replace(&mut self.previous, read_ticks());
        if previous.len() != self.previous.len() {
            return None;
        }

        let (mut user, mut system, mut all) = (0u64, 0u64, 0u64);
        let cores = previous
            .iter()
            .zip(&self.previous)
            .map(|(before, after)| {
                // Counters are u32 and wrap, so subtract with wrapping.
                let delta: [u64; 4] =
                    std::array::from_fn(|i| u64::from(after[i].wrapping_sub(before[i])));
                let total: u64 = delta.iter().sum();
                user += delta[CPU_STATE_USER as usize] + delta[CPU_STATE_NICE as usize];
                system += delta[CPU_STATE_SYSTEM as usize];
                all += total;
                match total {
                    0 => 0.0,
                    _ => (total - delta[CPU_STATE_IDLE as usize]) as f64 / total as f64,
                }
            })
            .collect();

        (all > 0).then(|| CpuUsage {
            user: user as f64 / all as f64,
            system: system as f64 / all as f64,
            cores,
            load_average: load_average(),
        })
    }
}

/// How many of the logical cores are efficiency cores. 0 on Intel Macs.
pub fn efficiency_core_count() -> usize {
    // SAFETY: `hw.perflevel1.logicalcpu` is a C int.
    unsafe { sys::sysctl::<i32>(c"hw.perflevel1.logicalcpu") }.map_or(0, |n| n as usize)
}

fn read_ticks() -> Vec<Ticks> {
    let mut cpu_count: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut info_len: libc::mach_msg_type_number_t = 0;
    // SAFETY: all out-pointers are valid for writes.
    let status = unsafe {
        libc::host_processor_info(
            sys::host(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut cpu_count,
            &mut info,
            &mut info_len,
        )
    };
    if status != libc::KERN_SUCCESS {
        return Vec::new();
    }

    // SAFETY: on success `info` holds `cpu_count` load-info records, which the kernel allocated in
    // our address space for us to free.
    unsafe {
        let records = std::slice::from_raw_parts(
            info.cast::<libc::processor_cpu_load_info>(),
            cpu_count as usize,
        );
        let ticks = records.iter().map(|r| r.cpu_ticks).collect();
        libc::vm_deallocate(
            sys::task(),
            info as libc::vm_address_t,
            info_len as usize * size_of::<libc::integer_t>(),
        );
        ticks
    }
}

fn load_average() -> [f64; 3] {
    let mut load = [0.0; 3];
    // SAFETY: `load` has room for the 3 values requested.
    unsafe { libc::getloadavg(load.as_mut_ptr(), 3) };
    load
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percents_add_up() {
        let usage = CpuUsage {
            user: 0.046,
            system: 0.046,
            cores: Vec::new(),
            load_average: [0.0; 3],
        };
        let p = usage.percents();
        assert_eq!((p.system, p.user, p.total, p.idle), (5, 5, 10, 90));
    }
}
