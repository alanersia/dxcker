use docker_domain::ResourceUsage;

#[derive(Debug, Clone, Default)]
pub struct CpuSample {
    pub total: u64,
    pub previous_total: u64,
    pub system: u64,
    pub previous_system: u64,
    pub online_cpus: u64,
}

pub fn calculate(
    cpu: &CpuSample,
    memory_usage: u64,
    memory_cache: u64,
    limit: u64,
) -> ResourceUsage {
    let cpu_delta = cpu.total.saturating_sub(cpu.previous_total);
    let system_delta = cpu.system.saturating_sub(cpu.previous_system);
    let cpu_percent = if cpu_delta == 0 || system_delta == 0 {
        0.0
    } else {
        cpu_delta as f64 / system_delta as f64 * cpu.online_cpus.max(1) as f64 * 100.0
    };
    ResourceUsage {
        cpu_percent,
        memory_bytes: memory_usage.saturating_sub(memory_cache),
        memory_limit: limit,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_cpu_and_memory_working_set() {
        let usage = calculate(
            &CpuSample {
                total: 150,
                previous_total: 100,
                system: 1_200,
                previous_system: 1_000,
                online_cpus: 4,
            },
            500,
            100,
            1_000,
        );
        assert_eq!(usage.cpu_percent, 100.0);
        assert_eq!(usage.memory_bytes, 400);
        assert_eq!(usage.memory_limit, 1_000);
        assert_eq!(calculate(&CpuSample::default(), 10, 20, 30).memory_bytes, 0);
    }
}
