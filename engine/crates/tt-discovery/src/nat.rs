use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use tokio::net::UdpSocket;
use tokio::sync::RwLock;
use tokio::time::timeout;
use url::Url;

const SSDP_MCAST: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
const SSDP_PORT: u16 = 1900;
const NAT_PMP_PORT: u16 = 5351;

#[derive(Debug, Clone)]
pub struct NatMappingState {
    pub local_ip: Ipv4Addr,
    pub mapped_port: u16,
    pub control_url: Option<String>,
    pub service_type: Option<String>,
    pub status: String,
}

/// Automatic UPnP IGD + NAT-PMP (RFC 6886) port mapper so TurboTorrent becomes connectable behind NAT.
#[derive(Clone)]
pub struct NatMapper {
    http: Client,
    state: Arc<RwLock<Option<NatMappingState>>>,
}

impl Default for NatMapper {
    fn default() -> Self {
        Self::new()
    }
}

impl NatMapper {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(4))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            state: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn status_text(&self) -> String {
        self.state
            .read()
            .await
            .as_ref()
            .map(|s| s.status.clone())
            .unwrap_or_else(|| "Oczekiwanie na UPnP / NAT-PMP".to_string())
    }

    /// Attempt NAT-PMP first (fast LAN RPC), then UPnP IGD SSDP + SOAP `AddPortMapping` for TCP and UDP.
    pub async fn map_port(&self, port: u16) -> String {
        let Some(local_ip) = detect_local_ipv4().await else {
            let msg = "Brak interfejsu IPv4".to_string();
            *self.state.write().await = Some(NatMappingState {
                local_ip: Ipv4Addr::LOCALHOST,
                mapped_port: port,
                control_url: None,
                service_type: None,
                status: msg.clone(),
            });
            return msg;
        };

        let oct = local_ip.octets();
        let guessed_gw = SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::new(oct[0], oct[1], oct[2], 1),
            NAT_PMP_PORT,
        ));

        if let Ok(ext_port) = nat_pmp_map_addr(guessed_gw, port).await {
            let msg = format!("NAT-PMP aktywne (port {ext_port})");
            *self.state.write().await = Some(NatMappingState {
                local_ip,
                mapped_port: ext_port,
                control_url: None,
                service_type: None,
                status: msg.clone(),
            });
            return msg;
        }

        match self.upnp_map_port(local_ip, port).await {
            Ok((ctrl, svc)) => {
                let msg = format!("UPnP aktywne (port {port})");
                *self.state.write().await = Some(NatMappingState {
                    local_ip,
                    mapped_port: port,
                    control_url: Some(ctrl),
                    service_type: Some(svc),
                    status: msg.clone(),
                });
                msg
            }
            Err(_) => {
                let msg = "Brak bramy UPnP / NAT-PMP".to_string();
                *self.state.write().await = Some(NatMappingState {
                    local_ip,
                    mapped_port: port,
                    control_url: None,
                    service_type: None,
                    status: msg.clone(),
                });
                msg
            }
        }
    }

    pub async fn unmap_ports(&self) {
        let guard = self.state.read().await.clone();
        if let Some(st) = guard {
            if let (Some(ctrl), Some(svc)) = (st.control_url, st.service_type) {
                for proto in ["TCP", "UDP"] {
                    let body = format!(
                        r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:DeletePortMapping xmlns:u="{svc}">
      <NewRemoteHost></NewRemoteHost>
      <NewExternalPort>{}</NewExternalPort>
      <NewProtocol>{proto}</NewProtocol>
    </u:DeletePortMapping>
  </s:Body>
</s:Envelope>"#,
                        st.mapped_port
                    );
                    let action = format!("\"{svc}#DeletePortMapping\"");
                    let _ = self
                        .http
                        .post(&ctrl)
                        .header("Content-Type", "text/xml; charset=\"utf-8\"")
                        .header("SOAPAction", action)
                        .body(body)
                        .send()
                        .await;
                }
            }
        }
    }

    async fn upnp_map_port(
        &self,
        local_ip: Ipv4Addr,
        port: u16,
    ) -> Result<(String, String), String> {
        let sock = UdpSocket::bind("0.0.0.0:0")
            .await
            .map_err(|e| e.to_string())?;
        let targets = [
            "urn:schemas-upnp-org:service:WANIPConnection:1",
            "urn:schemas-upnp-org:service:WANPPPConnection:1",
        ];

        let mut location: Option<String> = None;
        let mut service_type = targets[0].to_string();

        for st in targets {
            let msearch = format!(
                "M-SEARCH * HTTP/1.1\r\nHOST: {SSDP_MCAST}:{SSDP_PORT}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\n\r\n"
            );
            let _ = sock
                .send_to(
                    msearch.as_bytes(),
                    SocketAddr::V4(SocketAddrV4::new(SSDP_MCAST, SSDP_PORT)),
                )
                .await;

            let mut buf = [0u8; 2048];
            if let Ok(Ok((n, _))) = timeout(Duration::from_millis(750), sock.recv_from(&mut buf)).await
            {
                let text = String::from_utf8_lossy(&buf[..n]);
                for line in text.lines() {
                    if let Some(rest) = line.strip_prefix("LOCATION:").or_else(|| line.strip_prefix("Location:")).or_else(|| line.strip_prefix("location:")) {
                        location = Some(rest.trim().to_string());
                        service_type = st.to_string();
                        break;
                    }
                }
                if location.is_some() {
                    break;
                }
            }
        }

        let loc = location.ok_or_else(|| "no UPnP gateway found".to_string())?;
        let xml_resp = self
            .http
            .get(&loc)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .text()
            .await
            .map_err(|e| e.to_string())?;

        let ctrl_rel = extract_upnp_control_url(&xml_resp, &service_type)
            .ok_or_else(|| "controlURL missing in UPnP description".to_string())?;
        let base_url = Url::parse(&loc).map_err(|e| e.to_string())?;
        let ctrl_url = base_url
            .join(&ctrl_rel)
            .map_err(|e| e.to_string())?
            .to_string();

        for proto in ["TCP", "UDP"] {
            let soap = format!(
                r#"<?xml version="1.0"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:AddPortMapping xmlns:u="{service_type}">
      <NewRemoteHost></NewRemoteHost>
      <NewExternalPort>{port}</NewExternalPort>
      <NewProtocol>{proto}</NewProtocol>
      <NewInternalPort>{port}</NewInternalPort>
      <NewInternalClient>{local_ip}</NewInternalClient>
      <NewEnabled>1</NewEnabled>
      <NewPortMappingDescription>TurboTorrent</NewPortMappingDescription>
      <NewLeaseDuration>3600</NewLeaseDuration>
    </u:AddPortMapping>
  </s:Body>
</s:Envelope>"#
            );
            let action = format!("\"{service_type}#AddPortMapping\"");
            self.http
                .post(&ctrl_url)
                .header("Content-Type", "text/xml; charset=\"utf-8\"")
                .header("SOAPAction", action)
                .body(soap)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .error_for_status()
                .map_err(|e| e.to_string())?;
        }

        Ok((ctrl_url, service_type))
    }
}

/// Send RFC 6886 NAT-PMP mapping requests (opcode 2 = TCP, opcode 1 = UDP) to `gateway_addr`.
pub async fn nat_pmp_map_addr(gateway_addr: SocketAddr, port: u16) -> Result<u16, String> {
    let sock = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| e.to_string())?;
    sock.connect(gateway_addr).await.map_err(|e| e.to_string())?;

    let mut mapped_port = port;
    for opcode in [2u8, 1u8] {
        let mut req = [0u8; 12];
        req[0] = 0; // version 0
        req[1] = opcode;
        req[4..6].copy_from_slice(&port.to_be_bytes());
        req[6..8].copy_from_slice(&port.to_be_bytes());
        req[8..12].copy_from_slice(&3600u32.to_be_bytes());
        sock.send(&req).await.map_err(|e| e.to_string())?;

        let mut resp = [0u8; 32];
        let n = timeout(Duration::from_millis(650), sock.recv(&mut resp))
            .await
            .map_err(|_| "NAT-PMP timeout".to_string())?
            .map_err(|e| e.to_string())?;
        if n < 16 {
            return Err("short NAT-PMP response".into());
        }
        let result_code = u16::from_be_bytes([resp[2], resp[3]]);
        if result_code != 0 {
            return Err(format!("NAT-PMP error code {result_code}"));
        }
        mapped_port = u16::from_be_bytes([resp[10], resp[11]]);
    }
    Ok(mapped_port)
}

async fn detect_local_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    sock.connect("8.8.8.8:80").await.ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

fn extract_upnp_control_url(xml: &str, service_type: &str) -> Option<String> {
    let svc_pos = xml.find(service_type)?;
    let tail = &xml[svc_pos..];
    let start_tag = "<controlURL>";
    let end_tag = "</controlURL>";
    let s = tail.find(start_tag)? + start_tag.len();
    let e = tail[s..].find(end_tag)? + s;
    Some(tail[s..e].trim().to_string())
}
