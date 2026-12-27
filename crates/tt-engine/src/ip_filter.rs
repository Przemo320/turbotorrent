use std::net::{IpAddr, Ipv4Addr};

/// Fast O(log N) merged IPv4 blocklist supporting CIDR (`a.b.c.d/prefix`),
/// dash ranges (`a.b.c.d-e.f.g.h`), and P2P `.p2p` lines (`Name:a.b.c.d-e.f.g.h`).
#[derive(Debug, Clone, Default)]
pub struct IpFilter {
    ranges: Vec<(u32, u32)>,
}

impl IpFilter {
    pub fn parse(text: &str) -> Self {
        let mut raw = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            // Strip optional P2P label prefix ("SomeISP:1.2.3.0-1.2.3.255")
            let expr = if let Some((_, rhs)) = trimmed.rsplit_once(':') {
                rhs.trim()
            } else {
                trimmed
            };

            if let Some(range) = parse_cidr(expr).or_else(|| parse_dash_range(expr)) {
                raw.push(range);
            } else if let Ok(ip) = expr.parse::<Ipv4Addr>() {
                let n = u32::from(ip);
                raw.push((n, n));
            }
        }

        if raw.is_empty() {
            return Self { ranges: Vec::new() };
        }

        raw.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(raw.len());
        for (start, end) in raw {
            if let Some(last) = merged.last_mut() {
                if start <= last.1.saturating_add(1) {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            merged.push((start, end));
        }

        Self { ranges: merged }
    }

    pub fn rule_count(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_blocked(&self, ip: IpAddr) -> bool {
        if self.ranges.is_empty() {
            return false;
        }
        let IpAddr::V4(v4) = ip else {
            return false;
        };
        let target = u32::from(v4);
        self.ranges
            .binary_search_by(|&(start, end)| {
                if target < start {
                    std::cmp::Ordering::Greater
                } else if target > end {
                    std::cmp::Ordering::Less
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .is_ok()
    }
}

fn parse_cidr(expr: &str) -> Option<(u32, u32)> {
    let (ip_str, prefix_str) = expr.split_once('/')?;
    let ip: Ipv4Addr = ip_str.trim().parse().ok()?;
    let prefix: u32 = prefix_str.trim().parse().ok()?;
    if prefix > 32 {
        return None;
    }
    let mask = if prefix == 0 {
        0u32
    } else {
        !0u32 << (32 - prefix)
    };
    let start = u32::from(ip) & mask;
    let end = start | !mask;
    Some((start, end))
}

fn parse_dash_range(expr: &str) -> Option<(u32, u32)> {
    let (a_str, b_str) = expr.split_once('-')?;
    let a = u32::from(a_str.trim().parse::<Ipv4Addr>().ok()?);
    let b = u32::from(b_str.trim().parse::<Ipv4Addr>().ok()?);
    if a <= b {
        Some((a, b))
    } else {
        Some((b, a))
    }
}
