// author: kodeholic (powered by Claude)
// spec: v1.6 · 운영:RULE-TOOL-CONTRACT · 운영:RULE-AUTH-THREE · 운영:RULE-FMT-REPLY · 정:CAND-OPS-TOOL-HUB-FORM · model: claude-opus-5-5
//! hub 하나에 붙는 HTTP/1.1 — `host:port` · URL 둘 다 받는다(스킴이 없으면 `http://`) · `https://` 면 TLS(`--hub-ca` 를 주면 그 hub 인증서 하나로 · 없으면 시스템 신뢰 저장소) · 원격이면 그 자리에서 운영 토큰을 서명한다.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio_rustls::rustls;

pub struct Hub {
    pub url: String,
    pub source: &'static str,
    host: String,
    port: u16,
    token: Option<String>,
    tls: Option<Arc<rustls::ClientConfig>>,
}

pub struct Reply {
    pub status: u16,
    pub body: Value,
}

#[derive(serde::Serialize)]
struct OpsClaims<'a> {
    iss: &'a str,
    ops: bool,
    iat: u64,
    exp: u64,
}

pub const DEFAULT_HUB: &str = "http://127.0.0.1:11001";
pub const TOKEN_TTL_SECS: u64 = 60;

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn sign(api_key: &str, api_secret: &str) -> Result<String, String> {
    let iat = now_secs();
    let c = OpsClaims { iss: api_key, ops: true, iat, exp: iat + TOKEN_TTL_SECS };
    jsonwebtoken::encode(&jsonwebtoken::Header::default(), &c, &jsonwebtoken::EncodingKey::from_secret(api_secret.as_bytes())).map_err(|e| e.to_string())
}

impl Hub {
    pub fn resolve_with(flag: Option<&str>, env: Option<String>, ca_pem: Option<&[u8]>) -> Result<Hub, String> {
        let (raw, source) = match (flag, env) {
            (Some(f), _) => (f.to_string(), "--hub"),
            (None, Some(e)) if !e.is_empty() => (e, "OXADMIN_URL"),
            _ => (DEFAULT_HUB.to_string(), "기본값"),
        };
        let url = if raw.contains("://") { raw } else { format!("http://{raw}") };
        let (rest, secure) = match (url.strip_prefix("http://"), url.strip_prefix("https://")) {
            (Some(r), _) => (r, false),
            (None, Some(r)) => (r, true),
            _ => return Err(format!("스킴은 http · https 둘이다: {url}")),
        };
        let hostport = rest.split('/').next().unwrap_or(rest);
        let (host, port) = match hostport.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| format!("포트가 아니다: {p}"))?),
            None => (hostport.to_string(), if secure { 443 } else { 80 }),
        };
        let tls = match (secure, ca_pem) {
            (false, None) => None,
            (false, Some(_)) => return Err("--hub-ca 는 https hub 에만 쓴다".to_string()),
            (true, Some(pem)) => Some(pinned_config(pem)?),
            (true, None) => Some(system_config()?),
        };
        Ok(Hub { url: url.trim_end_matches('/').to_string(), source, host, port, token: None, tls })
    }


    pub fn with_token(mut self, t: Option<String>) -> Hub {
        self.token = t;
        self
    }

    pub fn loopback(&self) -> bool {
        matches!(self.host.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]")
    }

    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Reply, String> {
        let addr = (self.host.trim_matches(|c| c == '[' || c == ']'), self.port)
            .to_socket_addrs()
            .map_err(|e| format!("{}: {e}", self.url))?
            .next()
            .ok_or_else(|| format!("{}: 주소 없음", self.url))?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| format!("{}: {e}", self.url))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(30)));
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\nAccept: application/json\r\n", self.host, self.port);
        if let Some(t) = &self.token {
            req.push_str(&format!("Authorization: Bearer {t}\r\n"));
        }
        if body.is_some() || method == "POST" {
            req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", payload.len()));
        }
        req.push_str("\r\n");
        req.push_str(&payload);
        let mut raw = Vec::new();
        match &self.tls {
            None => {
                let mut s = tcp;
                s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
                s.read_to_end(&mut raw).map_err(|e| e.to_string())?;
            }
            Some(cfg) => {
                let name = rustls::pki_types::ServerName::try_from(self.host.trim_matches(|c| c == '[' || c == ']').to_string()).map_err(|e| format!("{}: tls 이름 {e}", self.url))?;
                let conn = rustls::ClientConnection::new(cfg.clone(), name).map_err(|e| format!("{}: tls {e}", self.url))?;
                let mut s = rustls::StreamOwned::new(conn, tcp);
                s.write_all(req.as_bytes()).map_err(|e| format!("{}: tls {e}", self.url))?;
                if let Err(e) = s.read_to_end(&mut raw)
                    && raw.is_empty()
                {
                    return Err(format!("{}: tls {e}", self.url));
                }
            }
        }
        parse(&raw)
    }
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

pub fn pinned_config(pem: &[u8]) -> Result<Arc<rustls::ClientConfig>, String> {
    let cert = rustls_pemfile::certs(&mut std::io::BufReader::new(pem))
        .next()
        .ok_or_else(|| "--hub-ca 에 인증서가 없다".to_string())?
        .map_err(|e| format!("--hub-ca: {e}"))?;
    let p = provider();
    let cfg = rustls::ClientConfig::builder_with_provider(p.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("tls: {e}"))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned { cert, provider: p }))
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

fn system_config() -> Result<Arc<rustls::ClientConfig>, String> {
    let mut roots = rustls::RootCertStore::empty();
    for c in rustls_native_certs::load_native_certs().certs {
        let _ = roots.add(c);
    }
    let cfg = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("tls: {e}"))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

#[derive(Debug)]
struct Pinned {
    cert: rustls::pki_types::CertificateDer<'static>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _name: &rustls::pki_types::ServerName<'_>,
        _ocsp: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if end_entity.as_ref() == self.cert.as_ref() {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

fn parse(raw: &[u8]) -> Result<Reply, String> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("응답 머리가 끝나지 않았다")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut body = raw[split + 4..].to_vec();
    let status = head.split_whitespace().nth(1).and_then(|x| x.parse::<u16>().ok()).ok_or("상태 줄이 없다")?;
    let chunked = head.lines().any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    if chunked {
        body = dechunk(&body);
    }
    let v = if body.is_empty() { Value::Null } else { serde_json::from_slice(&body).unwrap_or(Value::String(String::from_utf8_lossy(&body).to_string())) };
    Ok(Reply { status, body: v })
}

fn dechunk(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some(end) = b[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let size = usize::from_str_radix(String::from_utf8_lossy(&b[i..i + end]).trim(), 16).unwrap_or(0);
        i += end + 2;
        if size == 0 || i + size > b.len() {
            break;
        }
        out.extend_from_slice(&b[i..i + size]);
        i += size + 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_forms() {
        let h = Hub::resolve_with(Some("127.0.0.1:11002"), None, None).unwrap();
        assert_eq!((h.url.as_str(), h.source, h.port), ("http://127.0.0.1:11002", "--hub", 11002));
        let h = Hub::resolve_with(None, Some("http://10.0.0.2:11001/".into()), None).unwrap();
        assert_eq!((h.url.as_str(), h.source), ("http://10.0.0.2:11001", "OXADMIN_URL"));
        let h = Hub::resolve_with(None, None, None).unwrap();
        assert_eq!(h.source, "기본값");
        assert!(h.loopback());
    }

    #[test]
    fn an_https_hub_is_spoken_to_over_tls_pinned_or_by_system_roots() {
        let h = Hub::resolve_with(Some("https://127.0.0.1:11001"), None, None).expect("운영:RULE-TOOL-CONTRACT — https hub 도 붙는다(시스템 신뢰 저장소)");
        assert!(h.tls.is_some() && h.port == 11001 && h.url == "https://127.0.0.1:11001");
        let h = Hub::resolve_with(Some("https://hub.example"), None, None).expect("기본 포트");
        assert_eq!(h.port, 443);
        assert!(Hub::resolve_with(Some("https://127.0.0.1:11001"), None, Some(b"not a pem")).is_err(), "--hub-ca 에 인증서가 없으면 거절");
        assert!(Hub::resolve_with(Some("127.0.0.1:11001"), None, Some(b"x")).is_err(), "--hub-ca 는 https 에만");
        assert!(Hub::resolve_with(Some("ftp://h:1"), None, None).is_err());
    }

    #[test]
    fn a_tls_hub_answers_through_its_own_certificate_and_not_another() {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        let mk = || {
            let c = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).expect("cert");
            (c.cert.pem().into_bytes(), CertificateDer::from(c.cert.der().to_vec()), PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(c.key_pair.serialize_der())))
        };
        let (pem, der, key) = mk();
        let (other, _, _) = mk();
        let cfg = Arc::new(rustls::ServerConfig::builder_with_provider(provider()).with_safe_default_protocol_versions().expect("tls").with_no_client_auth().with_single_cert(vec![der], key).expect("cert"));
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = l.local_addr().expect("addr").port();
        std::thread::spawn(move || {
            for tcp in l.incoming().flatten() {
                let Ok(conn) = rustls::ServerConnection::new(cfg.clone()) else { continue };
                let mut s = rustls::StreamOwned::new(conn, tcp);
                let mut buf = [0u8; 2048];
                if s.read(&mut buf).is_err() {
                    continue;
                }
                let body = br#"{"ready":true}"#;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(body);
                s.conn.send_close_notify();
                let _ = s.flush();
            }
        });
        let url = format!("https://127.0.0.1:{port}");
        let r = Hub::resolve_with(Some(&url), None, Some(&pem)).expect("resolve").request("GET", "/healthz/ready", None).expect("운영:RULE-TOOL-CONTRACT — [hub.tls] 를 켠 hub 도 도구로 읽는다(--hub-ca = 그 hub 의 인증서)");
        assert_eq!((r.status, r.body), (200, serde_json::json!({ "ready": true })));
        assert!(Hub::resolve_with(Some(&url), None, Some(&other)).expect("resolve").request("GET", "/healthz/ready", None).is_err(), "다른 인증서로는 붙지 않는다");
    }

    #[test]
    fn chunked_body() {
        let r = parse(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n").unwrap();
        assert_eq!(r.status, 200);
        assert_eq!(r.body, serde_json::json!({ "a": 1 }));
    }
}
