use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::types::NetworkInterfaceInfo;

struct InterfaceCache {
    fetched_at: Instant,
    items: Vec<NetworkInterfaceInfo>,
}

fn cache() -> &'static Mutex<Option<InterfaceCache>> {
    static CACHE: OnceLock<Mutex<Option<InterfaceCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Enumerate active local network interfaces (`IPv4`/`IPv6`) cleanly without opening a console window.
pub fn list_network_interfaces() -> Vec<NetworkInterfaceInfo> {
    if let Ok(guard) = cache().lock() {
        if let Some(ref c) = *guard {
            if c.fetched_at.elapsed() < Duration::from_millis(100) {
                return c.items.clone();
            }
        }
    }

    let items = enumerate_interfaces_uncached();
    if let Ok(mut guard) = cache().lock() {
        *guard = Some(InterfaceCache {
            fetched_at: Instant::now(),
            items: items.clone(),
        });
    }
    items
}

#[cfg(windows)]
fn enumerate_interfaces_uncached() -> Vec<NetworkInterfaceInfo> {
    use std::net::Ipv6Addr;
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
    };

    let mut result = vec![NetworkInterfaceInfo {
        name: "Loopback (127.0.0.1)".to_string(),
        ip: "127.0.0.1".to_string(),
        is_up: true,
    }];

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut buf_len: u32 = 32 * 1024;
    let mut buf: Vec<u8> = vec![0u8; buf_len as usize];

    for _ in 0..3 {
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut buf_len,
            )
        };
        if rc == ERROR_BUFFER_OVERFLOW {
            buf.resize(buf_len as usize, 0);
            continue;
        }
        if rc != ERROR_SUCCESS {
            return result;
        }

        let mut adapter_ptr = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !adapter_ptr.is_null() {
            let adapter = unsafe { &*adapter_ptr };
            let name = unsafe { wide_ptr_to_string(adapter.FriendlyName) };
            let name = if name.is_empty() {
                "Network Adapter".to_string()
            } else {
                name
            };
            let oper_up = adapter.OperStatus == IfOperStatusUp;

            let mut ua_ptr = adapter.FirstUnicastAddress;
            while !ua_ptr.is_null() {
                let ua = unsafe { &*ua_ptr };
                let lp_sa = ua.Address.lpSockaddr;
                if !lp_sa.is_null() {
                    let family = unsafe { (*lp_sa).sa_family };
                    let parsed_ip = match family {
                        AF_INET => {
                            let sa4 = unsafe { &*(lp_sa as *const SOCKADDR_IN) };
                            let bytes = unsafe { sa4.sin_addr.S_un.S_addr }.to_ne_bytes();
                            Some(IpAddr::V4(Ipv4Addr::from(bytes)))
                        }
                        AF_INET6 => {
                            let sa6 = unsafe { &*(lp_sa as *const SOCKADDR_IN6) };
                            let bytes = unsafe { sa6.sin6_addr.u.Byte };
                            let v6 = Ipv6Addr::from(bytes);
                            // Skip link-local fe80:: addresses which require scope IDs
                            if (v6.segments()[0] & 0xffc0) == 0xfe80 {
                                None
                            } else {
                                Some(IpAddr::V6(v6))
                            }
                        }
                        _ => None,
                    };

                    if let Some(ip) = parsed_ip {
                        if !ip.is_unspecified() && !ip.is_loopback() {
                            let ip_str = ip.to_string();
                            if !result.iter().any(|x| x.ip == ip_str) {
                                result.push(NetworkInterfaceInfo {
                                    name: name.clone(),
                                    ip: ip_str,
                                    is_up: oper_up && is_ip_bindable(ip),
                                });
                            }
                        }
                    }
                }
                ua_ptr = ua.Next;
            }

            adapter_ptr = adapter.Next;
        }
        break;
    }

    result
}

#[cfg(windows)]
unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 512 && *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    String::from_utf16_lossy(slice)
}

#[cfg(not(windows))]
fn enumerate_interfaces_uncached() -> Vec<NetworkInterfaceInfo> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|a| NetworkInterfaceInfo {
            name: a.name.clone(),
            ip: a.ip().to_string(),
            is_up: is_ip_bindable(a.ip()),
        })
        .collect()
}

pub fn is_ip_bindable(ip: IpAddr) -> bool {
    UdpSocket::bind(SocketAddr::new(ip, 0)).is_ok()
}

/// Evaluate the configured interface binding:
/// - `""` -> `(None, false)` (unrestricted, kill-switch inactive)
/// - valid present IP or adapter name -> `(Some(ip), false)`
/// - configured interface missing/disconnected -> `(None, true)` (kill-switch ACTIVE!)
pub fn evaluate_interface_binding(bind_interface: &str) -> (Option<IpAddr>, bool) {
    let trimmed = bind_interface.trim();
    if trimmed.is_empty() {
        return (None, false);
    }

    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        if !ip.is_unspecified()
            && is_ip_bindable(ip)
            && (ip.is_loopback()
                || list_network_interfaces()
                    .iter()
                    .any(|a| a.is_up && a.ip.parse() == Ok(ip)))
        {
            return (Some(ip), false);
        } else {
            return (None, true);
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    let ifaces = list_network_interfaces();
    // Prefer matching IPv4 address for adapter name
    for iface in &ifaces {
        if iface.is_up && iface.name.to_ascii_lowercase() == lower {
            if let Ok(ip @ IpAddr::V4(_)) = iface.ip.parse::<IpAddr>() {
                if is_ip_bindable(ip) {
                    return (Some(ip), false);
                }
            }
        }
    }
    for iface in &ifaces {
        if iface.is_up && iface.name.to_ascii_lowercase() == lower {
            if let Ok(ip) = iface.ip.parse::<IpAddr>() {
                if is_ip_bindable(ip) {
                    return (Some(ip), false);
                }
            }
        }
    }

    // Adapter / IP not found or down -> trigger VPN kill-switch!
    (None, true)
}

#[allow(dead_code)]
pub fn default_unspecified_v4() -> IpAddr {
    IpAddr::V4(Ipv4Addr::UNSPECIFIED)
}
