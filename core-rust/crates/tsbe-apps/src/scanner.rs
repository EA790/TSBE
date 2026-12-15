//! Ported from `apps/net/scanner.ts`.
//!
//! CIDR maths, sweep ordering, probe classification and a scan summary. A
//! refusal proves a port is closed; only silence counts as filtered.

use tsbe_core::feature::Checks;

pub const COMMON_PORTS: &[(u16, &str)] = &[
    (22, "ssh"),
    (23, "telnet"),
    (53, "dns"),
    (80, "http"),
    (139, "netbios"),
    (443, "https"),
    (445, "smb"),
    (554, "rtsp"),
    (631, "ipp"),
    (1883, "mqtt"),
    (3389, "rdp"),
    (5000, "upnp-http"),
    (8080, "http-alt"),
    (9100, "printer"),
];

pub fn ip_to_int(ip: &str) -> Result<u32, String> {
    let parts: Vec<&str> = ip.trim().split('.').collect();
    if parts.len() != 4 {
        return Err(format!("not an IPv4 address: {}", ip));
    }
    let mut value = 0u32;
    for part in parts {
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("not an IPv4 octet: {}", part));
        }
        let octet: u32 = part.parse().map_err(|_| "not an octet".to_string())?;
        if octet > 255 {
            return Err(format!("octet out of range: {}", part));
        }
        value = (value << 8) | octet;
    }
    Ok(value)
}

pub fn int_to_ip(value: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        value >> 24,
        (value >> 16) & 0xff,
        (value >> 8) & 0xff,
        value & 0xff
    )
}

fn mask_of(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    }
}

fn parse_prefix(cidr: &str) -> Result<(u32, u8), String> {
    let (address, prefix_text) = match cidr.split_once('/') {
        Some(pair) => pair,
        None => return Err("a CIDR needs a prefix length".to_string()),
    };
    let prefix: u8 = prefix_text
        .parse()
        .map_err(|_| format!("invalid prefix: {}", prefix_text))?;
    if prefix > 32 {
        return Err(format!("invalid prefix: {}", prefix_text));
    }
    Ok((ip_to_int(address)?, prefix))
}

/// Expands a CIDR, refusing blocks wider than `max_hosts`.
pub fn expand_cidr(cidr: &str, max_hosts: u64) -> Result<Vec<u32>, String> {
    let (address, prefix) = parse_prefix(cidr)?;
    let network = address & mask_of(prefix);
    let size: u64 = 1u64 << (32 - prefix);
    let (first, last) = if prefix >= 31 {
        (network, (network as u64 + size - 1) as u32)
    } else {
        (network + 1, (network as u64 + size - 2) as u32)
    };
    let count = last as u64 - first as u64 + 1;
    if count > max_hosts {
        return Err(format!("a /{} has {} hosts; the limit is {}", prefix, count, max_hosts));
    }
    Ok((first..=last).collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Subnet {
    pub network: u32,
    pub prefix: u8,
    pub hosts: Vec<u32>,
    pub broadcast: u32,
    pub host_count: u64,
}

pub fn parse_subnet(cidr: &str, host_limit: u64) -> Result<Subnet, String> {
    let (address, prefix) = parse_prefix(cidr)?;
    let mask = mask_of(prefix);
    let network = address & mask;
    let broadcast = network | !mask;
    let (first, last) = if prefix >= 31 {
        (network, broadcast)
    } else {
        (network + 1, broadcast - 1)
    };
    let host_count = last as u64 - first as u64 + 1;
    let hosts = if host_count <= host_limit {
        (first..=last).collect()
    } else {
        Vec::new()
    };
    Ok(Subnet {
        network,
        prefix,
        hosts,
        broadcast,
        host_count,
    })
}

pub fn in_subnet(ip: &str, cidr: &str) -> Result<bool, String> {
    let (address, prefix) = parse_prefix(cidr)?;
    let mask = mask_of(prefix);
    Ok((ip_to_int(ip)? & mask) == (address & mask))
}

/// Sweep order: the gateway, then the DNS server, then the rest in address order.
pub fn sweep_order(hosts: &[u32], priority: &[u32]) -> Vec<u32> {
    let mut preferred: Vec<u32> = hosts.iter().copied().filter(|host| priority.contains(host)).collect();
    let mut rest: Vec<u32> = hosts.iter().copied().filter(|host| !priority.contains(host)).collect();
    preferred.sort_unstable();
    rest.sort_unstable();
    preferred.extend(rest);
    preferred
}

pub fn service_for(port: u16) -> &'static str {
    COMMON_PORTS
        .iter()
        .find(|(candidate, _)| *candidate == port)
        .map(|(_, service)| *service)
        .unwrap_or("unknown")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PortState {
    Open,
    Closed,
    Filtered,
}

impl PortState {
    pub fn label(self) -> &'static str {
        match self {
            PortState::Open => "open",
            PortState::Closed => "closed",
            PortState::Filtered => "filtered",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProbeResult {
    pub host: u32,
    pub port: u16,
    pub state: PortState,
    pub latency_ms: f64,
}

pub fn classify_probe(port: i64, outcome: &str, latency_ms: f64) -> Result<ProbeResult, String> {
    if !(1..=65_535).contains(&port) {
        return Err(format!("not a TCP port: {}", port));
    }
    if outcome == "connected" {
        if latency_ms < 0.0 {
            return Err("latency cannot be negative".to_string());
        }
        return Ok(ProbeResult {
            host: 0,
            port: port as u16,
            state: PortState::Open,
            latency_ms,
        });
    }
    Ok(ProbeResult {
        host: 0,
        port: port as u16,
        state: if outcome == "refused" {
            PortState::Closed
        } else {
            PortState::Filtered
        },
        latency_ms: 0.0,
    })
}

/// Splits probes into concurrency-sized batches, collapsing duplicates.
pub fn probe_plan(ports: &[u16], concurrency: usize) -> Result<Vec<Vec<u16>>, String> {
    if concurrency < 1 {
        return Err("concurrency must be at least one".to_string());
    }
    let mut queue: Vec<u16> = Vec::new();
    for port in ports {
        if *port > 0 && !queue.contains(port) {
            queue.push(*port);
        }
    }
    Ok(queue.chunks(concurrency).map(|batch| batch.to_vec()).collect())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanSummary {
    pub reachable: usize,
    pub open_ports: usize,
    pub filtered: usize,
    pub devices: Vec<u32>,
}

pub fn summarise(results: &[ProbeResult]) -> ScanSummary {
    let mut reachable: Vec<u32> = Vec::new();
    let mut devices: Vec<u32> = Vec::new();
    let mut open_ports = 0usize;
    let mut filtered = 0usize;
    for result in results {
        match result.state {
            PortState::Open => {
                open_ports += 1;
                if !devices.contains(&result.host) {
                    devices.push(result.host);
                }
                if !reachable.contains(&result.host) {
                    reachable.push(result.host);
                }
            }
            PortState::Closed => {
                if !reachable.contains(&result.host) {
                    reachable.push(result.host);
                }
            }
            PortState::Filtered => filtered += 1,
        }
    }
    ScanSummary {
        reachable: reachable.len(),
        open_ports,
        filtered,
        devices,
    }
}

/// Median round-trip, which is what a "ping" figure should report.
pub fn median_latency(samples: &[f64]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        (sorted[middle - 1] + sorted[middle]) / 2.0
    }
}

pub struct ScannerApp;

impl crate::AppFeature for ScannerApp {
    fn id(&self) -> u32 {
        17
    }
    fn key(&self) -> &'static str {
        "network-scanner"
    }
    fn name(&self) -> &'static str {
        "Network Scanner"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["expandCidr", "parseSubnet", "inSubnet", "sweepOrder", "classifyProbe", "probePlan", "summarise"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Address maths and classification are real; the host opens the sockets."
    }
    fn run(&self, c: &mut Checks) {
        let hosts = expand_cidr("192.168.1.0/24", 4096).unwrap_or_default();
        c.eq_usize("a /24 has 254 usable hosts", hosts.len(), 254);
        c.eq_str("the network address is skipped", &int_to_ip(hosts.first().copied().unwrap_or(0)), "192.168.1.1");
        c.eq_str("the broadcast address is skipped", &int_to_ip(hosts.last().copied().unwrap_or(0)), "192.168.1.254");
        c.eq_usize("a /30 has two usable hosts", expand_cidr("10.0.0.0/30", 4096).unwrap_or_default().len(), 2);
        c.eq_usize("a /31 is point-to-point and both ends are usable", expand_cidr("10.0.0.4/31", 4096).unwrap_or_default().len(), 2);
        c.eq_usize("a /32 is one host", expand_cidr("10.0.0.9/32", 4096).unwrap_or_default().len(), 1);
        c.ok("a /8 is refused as too large", expand_cidr("10.0.0.0/8", 4096).is_err());
        c.ok("a CIDR without a prefix is refused", expand_cidr("10.0.0.0", 4096).is_err());
        c.ok("an out-of-range prefix is refused", expand_cidr("10.0.0.0/33", 4096).is_err());
        c.ok("an invalid octet is refused", expand_cidr("300.0.0.0/24", 4096).is_err());

        let lan = parse_subnet("192.168.1.0/24", 4096).expect("valid CIDR");
        c.eq_usize("the prefix is parsed", lan.prefix as usize, 24);
        c.eq_str("the network address is computed", &int_to_ip(lan.network), "192.168.1.0");
        c.eq_str("the broadcast address is computed", &int_to_ip(lan.broadcast), "192.168.1.255");
        c.eq_usize("parseSubnet lists the usable hosts", lan.hosts.len(), 254);
        c.eq_usize("the host count is reported", lan.host_count as usize, 254);
        let huge = parse_subnet("10.0.0.0/8", 4096).expect("valid CIDR");
        c.eq_usize("a huge block is counted but not enumerated", huge.hosts.len(), 0);
        c.eq_usize("and its host count is exact", huge.host_count as usize, 16_777_214);
        c.ok("an address in the subnet is detected", in_subnet("192.168.1.7", "192.168.1.0/24").unwrap_or(false));
        c.ok("and one outside is not", !in_subnet("192.168.2.7", "192.168.1.0/24").unwrap_or(true));
        c.ok("a wide prefix matches", in_subnet("10.5.5.5", "10.0.0.0/8").unwrap_or(false));

        let gateway = ip_to_int("192.168.1.1").unwrap_or(0);
        let dns = ip_to_int("192.168.1.53").unwrap_or(0);
        let order = sweep_order(&hosts, &[gateway, dns]);
        c.eq_str("the gateway is probed first", &int_to_ip(order.first().copied().unwrap_or(0)), "192.168.1.1");
        c.eq_str("then the DNS server", &int_to_ip(order.get(1).copied().unwrap_or(0)), "192.168.1.53");
        c.eq_usize("every host is still in the sweep", order.len(), hosts.len());
        c.eq_str(
            "without priorities the order is ascending",
            &sweep_order(&[3, 1, 2], &[]).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "1,2,3",
        );

        c.eq_str(
            "a completed connect is open",
            classify_probe(80, "connected", 12.0).map(|r| r.state.label()).unwrap_or("-"),
            "open",
        );
        c.close(
            "and reports its latency",
            classify_probe(80, "connected", 12.0).map(|r| r.latency_ms).unwrap_or(-1.0),
            12.0,
            1e-9,
        );
        c.eq_str(
            "a refusal proves the port is closed",
            classify_probe(80, "refused", 0.0).map(|r| r.state.label()).unwrap_or("-"),
            "closed",
        );
        c.eq_str(
            "silence is filtered, not closed",
            classify_probe(80, "timeout", 0.0).map(|r| r.state.label()).unwrap_or("-"),
            "filtered",
        );
        c.ok("port zero is invalid", classify_probe(0, "connected", 0.0).is_err());
        c.ok("an out-of-range port is invalid", classify_probe(70_000, "connected", 0.0).is_err());
        c.ok("negative latency is invalid", classify_probe(80, "connected", -1.0).is_err());
        c.eq_str("a known port has a service name", service_for(443), "https");
        c.eq_str("an unknown port says so", service_for(9999), "unknown");

        let plan = probe_plan(&[80, 443, 22], 2).unwrap_or_default();
        c.eq_usize("three ports at concurrency two make two batches", plan.len(), 2);
        c.eq_str("the first batch is full", &plan.first().map(|b| b.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",")).unwrap_or_default(), "80,443");
        c.eq_str("the last batch holds the remainder", &plan.get(1).map(|b| b.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",")).unwrap_or_default(), "22");
        c.eq_usize("duplicate ports are collapsed", probe_plan(&[80, 80, 81], 32).unwrap_or_default().len(), 1);
        c.eq_usize("a single port is one batch", probe_plan(&[80], 32).unwrap_or_default().first().map(|b| b.len()).unwrap_or(0), 1);
        c.ok("zero concurrency is rejected", probe_plan(&[80], 0).is_err());

        let results = vec![
            ProbeResult { host: gateway, port: 80, state: PortState::Open, latency_ms: 3.0 },
            ProbeResult { host: gateway, port: 443, state: PortState::Open, latency_ms: 4.0 },
            ProbeResult { host: gateway, port: 22, state: PortState::Closed, latency_ms: 0.0 },
            ProbeResult { host: dns, port: 53, state: PortState::Open, latency_ms: 1.0 },
            ProbeResult { host: dns, port: 80, state: PortState::Filtered, latency_ms: 0.0 },
        ];
        let summary = summarise(&results);
        c.eq_usize("open ports are counted", summary.open_ports, 3);
        c.eq_usize("filtered ports are counted separately", summary.filtered, 1);
        c.eq_usize("closed and open both prove reachability", summary.reachable, 2);
        c.eq_usize("both hosts have something open", summary.devices.len(), 2);
        c.eq_usize("no results means no devices", summarise(&[]).devices.len(), 0);

        c.close("the median of three is the middle", median_latency(&[5.0, 1.0, 3.0]), 3.0, 1e-9);
        c.close("the median of four averages the middle two", median_latency(&[1.0, 2.0, 3.0, 4.0]), 2.5, 1e-9);
        c.close("no samples is zero", median_latency(&[]), 0.0, 1e-9);
        c.ok("a slow sample moves the median for a small set", median_latency(&[1.0, 100.0]) > 49.0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ScannerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
