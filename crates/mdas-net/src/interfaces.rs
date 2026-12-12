use std::net::{IpAddr, Ipv4Addr};

use getifaddrs::{getifaddrs, InterfaceFlags};
use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("failed to enumerate network interfaces: {0}")]
    InterfaceEnum(#[from] std::io::Error),
    #[error("QR generation failed: {0}")]
    Qr(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawInterface {
    pub name: String,
    pub ip: IpAddr,
    pub is_up: bool,
    pub is_loopback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanInterface {
    pub name: String,
    pub ipv4: Ipv4Addr,
    pub score: i32,
}

const VIRTUAL_KEYWORDS: &[&str] = &[
    "vethernet",
    "hyper-v",
    "wsl",
    "docker",
    "veth",
    "br-",
    "tun",
    "tap",
    "wg",
    "wireguard",
    "wintun",
    "nordlynx",
    "tailscale",
    "zerotier",
    "vmnet",
    "vmware",
    "virtualbox",
    "vbox",
    "loopback",
    "utun",
    "awdl",
    "llw",
];

pub fn is_virtual_interface_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIRTUAL_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

pub fn is_apipa_v4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    oct[0] == 169 && oct[1] == 254
}

pub fn filter_and_rank_interfaces(raw: Vec<RawInterface>) -> Vec<LanInterface> {
    let mut ranked: Vec<LanInterface> = raw
        .into_iter()
        .filter(|iface| iface.is_up && !iface.is_loopback)
        .filter(|iface| !is_virtual_interface_name(&iface.name))
        .filter_map(|iface| match iface.ip {
            IpAddr::V4(v4) if !v4.is_loopback() && !is_apipa_v4(v4) && !v4.is_unspecified() => {
                let score = score_interface(&iface.name, v4);
                Some(LanInterface {
                    name: iface.name,
                    ipv4: v4,
                    score,
                })
            }
            _ => None,
        })
        .collect();

    ranked.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
    ranked
}

fn score_interface(name: &str, ip: Ipv4Addr) -> i32 {
    let lower = name.to_ascii_lowercase();
    let mut score = if ip.is_private() { 50 } else { 10 };

    if lower.contains("ethernet") || lower.starts_with("eth") || lower.starts_with("en") {
        score += 50;
    } else if lower.contains("wi-fi") || lower.contains("wifi") || lower.starts_with("wl") {
        score += 40;
    }

    // Prefer typical home/office 192.168.x.x or 10.x.x.x slightly over 172.16-31.x.x
    let oct = ip.octets();
    if oct[0] == 192 && oct[1] == 168 {
        score += 10;
    } else if oct[0] == 10 {
        score += 5;
    }

    score
}

pub fn discover_lan_interfaces() -> Result<Vec<LanInterface>, NetError> {
    let raw = getifaddrs()?
        .into_iter()
        .filter_map(|iface| {
            let ip = iface.address.ip_addr()?;
            Some(RawInterface {
                name: iface.name,
                ip,
                is_up: iface.flags.contains(InterfaceFlags::UP),
                is_loopback: iface.flags.contains(InterfaceFlags::LOOPBACK),
            })
        })
        .collect();

    Ok(filter_and_rank_interfaces(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_virtual_adapters_and_prefers_physical_ethernet_and_wifi() {
        let raw = vec![
            RawInterface {
                name: "vEthernet (WSL)".into(),
                ip: IpAddr::V4(Ipv4Addr::new(172, 24, 160, 1)),
                is_up: true,
                is_loopback: false,
            },
            RawInterface {
                name: "docker0".into(),
                ip: IpAddr::V4(Ipv4Addr::new(172, 17, 0, 1)),
                is_up: true,
                is_loopback: false,
            },
            RawInterface {
                name: "Wi-Fi".into(),
                ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)),
                is_up: true,
                is_loopback: false,
            },
            RawInterface {
                name: "Ethernet".into(),
                ip: IpAddr::V4(Ipv4Addr::new(192, 168, 1, 10)),
                is_up: true,
                is_loopback: false,
            },
            RawInterface {
                name: "LinkLocal".into(),
                ip: IpAddr::V4(Ipv4Addr::new(169, 254, 12, 3)),
                is_up: true,
                is_loopback: false,
            },
            RawInterface {
                name: "Tailscale".into(),
                ip: IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2)),
                is_up: true,
                is_loopback: false,
            },
        ];

        let ranked = filter_and_rank_interfaces(raw);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].name, "Ethernet");
        assert_eq!(ranked[1].name, "Wi-Fi");
    }
}
