// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-AUX-TASK · 연:AUX.op.TASK · 운영:RULE-READ-USER-PROBE · 정:CAND-AUX-TASK-CLIENT-REQUEST · 연:RULE-AUX-TASK-PROC · 연:RULE-AUX-TASK-TYPES · 연:RULE-AUX-PROBE-PARAMS · 연:RULE-AUX-SERVER-POLICY · model: claude-opus-5-5
//! `TASK` — 서버가 발제(`req_id` 단조증가) · 클라 `report` 를 새 프레임으로 받는다 · 클라가 보낸 `request` 는 빈 성공 · probe 시한 3s.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use oxsig::msg::{ProbeParams, ProbeResult, TaskReq, TaskType};
use oxsig::{Failure, Op};
use tokio::sync::oneshot;

pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

struct Waiting {
    session: String,
    tx: oneshot::Sender<ProbeResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFit {
    Resolves,
    Unknown,
    OtherSession,
}

pub fn report_fit(opened_by: Option<&str>, reporter: &str) -> ReportFit {
    match opened_by {
        None => ReportFit::Unknown,
        Some(s) if s == reporter => ReportFit::Resolves,
        Some(_) => ReportFit::OtherSession,
    }
}

#[derive(Default)]
pub struct Probes {
    next: AtomicU32,
    waiting: Mutex<HashMap<u32, Waiting>>,
}

impl Probes {
    pub fn open(&self, session: &str) -> (u32, oneshot::Receiver<ProbeResult>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let (tx, rx) = oneshot::channel();
        if let Ok(mut g) = self.waiting.lock() {
            g.insert(id, Waiting { session: session.to_string(), tx });
        }
        (id, rx)
    }

    pub fn close(&self, id: u32) {
        if let Ok(mut g) = self.waiting.lock() {
            g.remove(&id);
        }
    }

    fn report(&self, session: &str, id: u32, r: ProbeResult) -> ReportFit {
        let Ok(mut g) = self.waiting.lock() else { return ReportFit::Unknown };
        let fit = report_fit(g.get(&id).map(|w| w.session.as_str()), session);
        if fit == ReportFit::Resolves
            && let Some(w) = g.remove(&id)
        {
            let _ = w.tx.send(r);
        }
        fit
    }
}

pub fn task_from_client(p: &Probes, session: &str, body: &serde_json::Value) -> Result<serde_json::Value, Failure> {
    match oxsig::code::body::<TaskReq>(body)? {
        TaskReq::Request { .. } => Ok(serde_json::Value::Null),
        TaskReq::Report { req_id, result, .. } => {
            let fit = p.report(session, req_id, *result);
            if fit == ReportFit::OtherSession {
                tracing::info!(kind = "diag", spec = "SV-IMPL-AUX-TASK", session = %session, req_id, "in.why" = "report from a session the task was not sent to", "probe report not joined");
            }
            Ok(serde_json::Value::Null)
        }
    }
}

pub async fn probe(p: &Probes, session: &str, conn: &crate::ses::Conn, params: ProbeParams) -> Option<ProbeResult> {
    let (id, rx) = p.open(session);
    let req = TaskReq::Request { req_id: id, type_: TaskType::Probe, params };
    let sent = conn.send(crate::ses::Out::Notice { op: Op::Task, body: serde_json::to_vec(&req).unwrap_or_default(), receipt: None });
    if !sent {
        p.close(id);
        return None;
    }
    match tokio::time::timeout(PROBE_TIMEOUT, rx).await {
        Ok(Ok(r)) => Some(r),
        _ => {
            p.close(id);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_request_is_empty_success_report_resolves() {
        let p = Probes::default();
        let v = task_from_client(&p, "s", &serde_json::json!({"phase":"request","req_id":1,"type":"probe","params":{}}));
        assert_eq!(v, Ok(serde_json::Value::Null));
        let (id, mut rx) = p.open("s");
        let other = task_from_client(&p, "t", &serde_json::json!({"phase":"report","req_id":id,"type":"probe","result":{"error":"forged"}}));
        assert_eq!(other, Ok(serde_json::Value::Null), "정:IMPL-AUX-TASK — another session's report is an empty success");
        assert!(rx.try_recv().is_err(), "정:IMPL-AUX-TASK — another session's report does not close the probe");
        let r = task_from_client(&p, "s", &serde_json::json!({"phase":"report","req_id":id,"type":"probe","result":{}}));
        assert!(r.is_ok());
        assert!(rx.try_recv().is_ok());
        assert!(task_from_client(&p, "s", &serde_json::json!({"phase":"x"})).is_err_and(|f| f.code == oxsig::Code::InvalidPayload.num()));
    }

    #[test]
    fn a_malformed_task_answers_by_the_one_number_space() {
        let p = Probes::default();
        let code = |v: serde_json::Value| task_from_client(&p, "s", &v).map_err(|f| f.code);
        let (missing, invalid) = (Err(oxsig::Code::MissingField.num()), Err(oxsig::Code::InvalidPayload.num()));
        assert_eq!(code(serde_json::json!({"phase":"request","type":"probe","params":{}})), missing, "연:RULE-AUX-TASK-PROC — no req_id is MISSING_FIELD");
        assert_eq!(code(serde_json::json!({"phase":"request","req_id":1,"params":{}})), missing, "연:RULE-AUX-TASK-PROC — no type is MISSING_FIELD");
        assert_eq!(code(serde_json::json!({"phase":"report","type":"probe","result":{}})), missing, "연:RULE-AUX-TASK-PROC — a report without req_id is MISSING_FIELD");
        assert_eq!(code(serde_json::json!({"phase":"request","req_id":1,"type":"nope","params":{}})), invalid, "연:RULE-AUX-TASK-PROC — an unknown type is INVALID_PAYLOAD");
        assert_eq!(code(serde_json::json!({"phase":"request","req_id":"1","type":"probe","params":{}})), invalid, "연:RULE-ERR-ONE-NUMBER-ONE-MEANING — a field of the wrong type is INVALID_PAYLOAD");
    }
}
