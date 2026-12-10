// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:SES.http.TOKEN · SDK:RULE-PLAT-SERVER · 연:RULE-SES-TOKEN-AXES-SEPARATE · model: claude-opus-5-5
//! 토큰 발급 — 앱(서버 프로그램)이 hub 에서 API 키로 직접 받는다(연:SES.http.TOKEN · SDK:RULE-PLAT-SERVER 토큰).
//! ★참가자 종류(`participant_type` — 1 녹음 · 2 봇)와 투명(`hidden`)은 앱이 고른다 — SDK 는 정하거나 묶지 않는다(연:RULE-SES-TOKEN-AXES-SEPARATE).
//! 요청 꼴은 생성 wire 의 `TokenReq` 그대로다(손으로 다시 적지 않는다).

use serde_json::Value;

use crate::error::Error;
use crate::generated::ws_wire::TokenReq;
use crate::http;

pub async fn issue_token(base: &str, req: &TokenReq) -> Result<String, Error> {
    issue_token_with_root(base, req, None).await
}

pub async fn issue_token_with_root(base: &str, req: &TokenReq, root_pem: Option<&[u8]>) -> Result<String, Error> {
    let body = serde_json::to_value(req).map_err(|e| Error::transport(e.to_string()))?;
    let tls = match root_pem {
        Some(p) => Some(crate::tls::client_config(Some(p))?),
        None => None,
    };
    let r = http::call(base, tls.as_ref(), "POST", "/auth/token", &[], Some(&body)).await?;
    if r.status >= 400 {
        return Err(Error::from_failure(&r.body));
    }
    r.body.get("token").and_then(Value::as_str).map(str::to_string).ok_or_else(|| Error::transport(format!("토큰 응답에 token 이 없다: {}", r.body)))
}
