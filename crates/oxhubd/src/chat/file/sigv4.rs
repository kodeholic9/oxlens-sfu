// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-DRIVER · 연:RULE-CHAT-FILE-DOWNLOAD · 연:RULE-CHAT-FILE-UPLOAD · model: claude-opus-5-5
//! S3 서명 주소 — AWS Signature Version 4 쿼리 서명(`X-Amz-*`) · 서명할 머리는 `host` 와 부르는 쪽이 준 것(올리기 — `content-length` · `if-none-match`) · 몸은 `UNSIGNED-PAYLOAD` · 날짜 · 지역 · 서비스 `s3` 범위의 키 사슬.

use hmac::{Hmac, Mac};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use sha2::{Digest, Sha256};

const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Creds {
    pub access_key: String,
    pub secret_key: String,
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presign<'a> {
    pub method: &'a str,
    pub scheme: &'a str,
    pub host: &'a str,
    pub path: &'a str,
    pub region: &'a str,
    pub amz_date: &'a str,
    pub expires: u64,
    pub extra: &'a [(&'a str, String)],
    pub headers: &'a [(&'a str, String)],
}

pub fn enc(s: &str) -> String {
    utf8_percent_encode(s, UNRESERVED).to_string()
}

pub fn enc_path(p: &str) -> String {
    p.split('/').map(enc).collect::<Vec<_>>().join("/")
}

fn hmac(key: &[u8], msg: &str) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac key");
    m.update(msg.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn amz_date(ms: u64) -> String {
    let t = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(i64::try_from(ms).unwrap_or(0)).unwrap_or_default();
    t.format("%Y%m%dT%H%M%SZ").to_string()
}

pub fn presign(c: &Creds, p: &Presign<'_>) -> String {
    let day = &p.amz_date[..8];
    let scope = format!("{day}/{}/s3/aws4_request", p.region);
    let mut heads: Vec<(String, String)> = p.headers.iter().map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string())).collect();
    heads.push(("host".into(), p.host.to_string()));
    heads.sort();
    let names = heads.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let lines = heads.iter().map(|(k, v)| format!("{k}:{v}\n")).collect::<String>();
    let mut q: Vec<(String, String)> = vec![
        ("X-Amz-Algorithm".into(), "AWS4-HMAC-SHA256".into()),
        ("X-Amz-Credential".into(), format!("{}/{scope}", c.access_key)),
        ("X-Amz-Date".into(), p.amz_date.to_string()),
        ("X-Amz-Expires".into(), p.expires.to_string()),
        ("X-Amz-SignedHeaders".into(), names.clone()),
    ];
    if let Some(t) = &c.token {
        q.push(("X-Amz-Security-Token".into(), t.clone()));
    }
    for (k, v) in p.extra {
        q.push(((*k).to_string(), v.clone()));
    }
    let mut enc_q: Vec<(String, String)> = q.iter().map(|(k, v)| (enc(k), enc(v))).collect();
    enc_q.sort();
    let query = enc_q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let path = enc_path(p.path);
    let canonical = format!("{}\n{path}\n{query}\n{lines}\n{names}\nUNSIGNED-PAYLOAD", p.method);
    let to_sign = format!("AWS4-HMAC-SHA256\n{}\n{scope}\n{}", p.amz_date, hex(&Sha256::digest(canonical.as_bytes())));
    let k = hmac(format!("AWS4{}", c.secret_key).as_bytes(), day);
    let k = hmac(&k, p.region);
    let k = hmac(&k, "s3");
    let k = hmac(&k, "aws4_request");
    let sig = hex(&hmac(&k, &to_sign));
    format!("{}://{}{path}?{query}&X-Amz-Signature={sig}", p.scheme, p.host)
}
