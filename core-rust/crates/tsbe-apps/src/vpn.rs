//! Ported from `apps/net/vpn.ts`.
//!
//! Route selection by longest prefix, split tunnelling rules, MTU and
//! fragmentation, handshake rekey accounting and tunnel choice.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub cidr: String,
    pub gateway: String,
}

fn ipv4(text: &str) -> Result<u32, String> {
    let parts: Vec<&str> = text.trim().split('.').collect();
    if parts.len() != 4 {
        return Err("an IPv4 address needs four octets".to_string());
    }
    let mut value = 0u32;
    for part in parts {
        let octet: u8 = part.parse().map_err(|_| "not an octet".to_string())?;
        value = (value << 8) | octet as u32;
    }
    Ok(value)
}

fn parse_cidr(cidr: &str) -> Result<(u32, u8), String> {
    let (address, prefix) = cidr.split_once('/').ok_or("a route needs a prefix length")?;
    let prefix: u8 = prefix.parse().map_err(|_| "not a prefix length".to_string())?;
    if prefix > 32 {
        return Err("an IPv4 prefix cannot exceed 32".to_string());
    }
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    Ok((ipv4(address)? & mask, prefix))
}

fn contains(network: u32, prefix: u8, address: u32) -> bool {
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    address & mask == network
}

/// The most specific route that covers the destination.
pub fn lookup_route(routes: &[Route], destination: &str) -> Option<Route> {
    let address = ipv4(destination).ok()?;
    routes
        .iter()
        .filter_map(|route| parse_cidr(&route.cidr).ok().map(|(network, prefix)| (route, network, prefix)))
        .filter(|(_, network, prefix)| contains(*network, *prefix, address))
        .max_by_key(|(_, _, prefix)| *prefix)
        .map(|(route, _, _)| route.clone())
}

/// Sorts routes most-specific first and drops exact duplicates.
pub fn normalise_routes(routes: &[Route]) -> Result<Vec<Route>, String> {
    let mut parsed: Vec<(Route, u8)> = Vec::new();
    for route in routes {
        let (_, prefix) = parse_cidr(&route.cidr)?;
        if !parsed.iter().any(|(existing, _)| existing.cidr == route.cidr) {
            parsed.push((route.clone(), prefix));
        }
    }
    parsed.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cidr.cmp(&right.0.cidr)));
    Ok(parsed.into_iter().map(|(route, _)| route).collect())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppPolicy {
    All,
    None,
}

/// Split tunnelling: an explicit allow list wins, then the block list, then all.
pub fn app_allowed(allow: &[&str], block: &[&str], name: &str) -> bool {
    if !allow.is_empty() {
        return allow.iter().any(|candidate| candidate.eq_ignore_ascii_case(name));
    }
    !block.iter().any(|candidate| candidate.eq_ignore_ascii_case(name))
}

/// The usable tunnel MTU after the outer header, never below IPv4's minimum.
pub fn tunnel_mtu(link_mtu: u32, overhead: u32) -> u32 {
    link_mtu.saturating_sub(overhead).max(576)
}

/// Splits a packet into MTU-sized fragments.
pub fn fragment(packet: &[u8], mtu: usize) -> Result<Vec<Vec<u8>>, String> {
    if mtu == 0 {
        return Err("an MTU must be positive".to_string());
    }
    if packet.is_empty() {
        return Ok(Vec::new());
    }
    Ok(packet.chunks(mtu).map(|chunk| chunk.to_vec()).collect())
}

#[derive(Clone, Debug)]
pub struct Handshake {
    pub sent: u64,
    pub received: u64,
    pub rekey_after: u64,
}

impl Handshake {
    pub fn new(rekey_after: u64) -> Self {
        Self { sent: 0, received: 0, rekey_after }
    }

    /// Counts a sent packet; returns true when a rekey is now due.
    pub fn send(&mut self) -> bool {
        self.sent += 1;
        self.rekey_after > 0 && self.sent % self.rekey_after == 0
    }

    pub fn receive(&mut self) -> bool {
        self.received += 1;
        self.rekey_after > 0 && self.received % self.rekey_after == 0
    }
}

/// Picks the tunnel with the best latency/load mix.
pub fn choose_tunnel(candidates: &[(String, f64, f64)]) -> Option<String> {
    candidates
        .iter()
        .min_by(|left, right| {
            let score = |item: &(String, f64, f64)| item.1 * 0.7 + item.2 * 0.3;
            score(left).partial_cmp(&score(right)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(name, _, _)| name.clone())
}

pub struct VpnApp;

impl crate::AppFeature for VpnApp {
    fn id(&self) -> u32 {
        47
    }
    fn key(&self) -> &'static str {
        "vpn"
    }
    fn name(&self) -> &'static str {
        "VPN"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["lookupRoute", "normaliseRoutes", "appAllowed", "tunnelMtu", "fragment", "Handshake", "chooseTunnel"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "system"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Routing and framing maths are real; the host owns the tunnel."
    }
    fn run(&self, c: &mut Checks) {
        let routes = vec![
            Route { cidr: "0.0.0.0/0".into(), gateway: "vpn".into() },
            Route { cidr: "10.0.0.0/8".into(), gateway: "corp".into() },
            Route { cidr: "10.1.0.0/16".into(), gateway: "lab".into() },
        ];
        c.eq_str(
            "the longest prefix wins",
            &lookup_route(&routes, "10.1.2.3").map(|r| r.gateway).unwrap_or_default(),
            "lab",
        );
        c.eq_str(
            "a shorter prefix is used when it is all that fits",
            &lookup_route(&routes, "10.2.0.1").map(|r| r.gateway).unwrap_or_default(),
            "corp",
        );
        c.eq_str(
            "the default route catches the rest",
            &lookup_route(&routes, "8.8.8.8").map(|r| r.gateway).unwrap_or_default(),
            "vpn",
        );
        c.ok("an invalid destination has no route", lookup_route(&routes, "nope").is_none());

        let normalised = normalise_routes(&routes).unwrap_or_default();
        c.eq_str("routes sort most specific first", &normalised.first().map(|r| r.cidr.clone()).unwrap_or_default(), "10.1.0.0/16");
        c.eq_usize("duplicates are dropped", normalise_routes(&[routes[1].clone(), routes[1].clone()]).unwrap_or_default().len(), 1);
        c.ok("an invalid CIDR is rejected", normalise_routes(&[Route { cidr: "10.0.0.0/33".into(), gateway: "x".into() }]).is_err());

        c.ok("an empty allow list permits everything", app_allowed(&[], &[], "browser"));
        c.ok("the allow list restricts", app_allowed(&["browser"], &[], "browser"));
        c.ok("and excludes others", !app_allowed(&["browser"], &[], "game"));
        c.ok("the block list excludes", !app_allowed(&[], &["game"], "Game"));

        c.eq_usize("the tunnel MTU subtracts overhead", tunnel_mtu(1500, 60) as usize, 1440);
        c.eq_usize("and never drops below 576", tunnel_mtu(500, 60) as usize, 576);

        let pieces = fragment(&[0u8; 3000], 1400).unwrap_or_default();
        c.eq_usize("a packet fragments to fit the MTU", pieces.len(), 3);
        c.eq_usize("the last fragment is short", pieces.last().map(|p| p.len()).unwrap_or(0), 200);
        c.ok("a zero MTU is rejected", fragment(&[0u8; 10], 0).is_err());
        c.eq_usize("an empty packet has no fragments", fragment(&[], 1400).unwrap_or_default().len(), 0);

        let mut handshake = Handshake::new(3);
        c.ok("the first packet does not rekey", !handshake.send());
        c.ok("the second does not either", !handshake.send());
        c.ok("the third does", handshake.send());
        c.ok("receiving counts separately", {
            handshake.receive();
            handshake.received == 1
        });

        c.eq_str(
            "the tunnel with the best mix is chosen",
            &choose_tunnel(&[
                ("fast-far".into(), 20.0, 10.0),
                ("slow-near".into(), 5.0, 90.0),
                ("balanced".into(), 8.0, 20.0),
            ])
            .unwrap_or_default(),
            "balanced",
        );
        c.ok("no candidates means no tunnel", choose_tunnel(&[]).is_none());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::VpnApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
