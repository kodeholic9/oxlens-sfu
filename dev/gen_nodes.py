#!/usr/bin/env python3
# author: kodeholic (powered by Claude)
# spec: v1.2 @124a233 · 정:IMPL-CFG-SYSTEM-FILE 정:RULE-BUS-SHAPE 정:RULE-OPS-LOGGER 운영 규격서 §7-1 · §8-1 · §8-3 · model: claude-opus-5-5
"""개발 실증 형상 생성기 — node 마다 시스템 파일 하나(hub 1974 부터 연속).

    python3 dev/gen_nodes.py 3

로그 — node 마다 로거 유닛 하나(hub 안 inproc — 정:RULE-OPS-LOGGER) · {LOG_ROOT}/{node}/ox.log.{날짜} · 소켓 {LOG_ROOT}/{node}/log.sock
포트 — hub HTTP 1974+i · sfu gRPC 50061+i · sfu UDP 20000+i · sfu TCP 20000+i(정:IMPL — TCP 전송로 · 설정됐을 때만 광고) · 버스 7447+i · 녹음 유닛 gRPC 50161+i(50071+i 는 용량 측정기 oxcap 몫 — 20261120 겹침)
zenoh 입구 — node 마다 하나 · tls/127.0.0.1:{7547+i}(정:RULE-CHAT-EXT-SUB) · 시험용 PKI dev/pki(bash dev/gen_pki.sh) · 3rd 계정 ox_3rd(구독 "" · "talk" · 사실 "*" — zenoh 사실 구독)
webhook — 3rd 계정 ox_hook(사실 "*")의 운반 · 수신처 = 2층 하네스의 수신 봇 http://127.0.0.1:19790/hook(정:RULE-HOOK-WEBHOOK · 하네스가 서버와 함께 띄운다)
봇 유닛 — node 마다 하나(정:IMPL-OPS-BOT-UNIT · role = "bot" · Handle addr = --grpc-listen 50261+i · 봇 계정 ox_k_bot — 유닛이 이 계정으로 방마다 /auth/token 을 스스로 부른다)
파일 기능 — 저장소 node 는 첫 node 하나(정:IMPL-CHAT-FILE-DRIVER · [file] driver = "local" · base = {FILE_ROOT}) · 다른 node 는 [file] 이 없어 파일 경로가 FILE_DISABLED · 그 node 의 녹음 유닛은 [data] file_base 로 첫 node 에 녹취를 올린다(정:IMPL-OPS-REC-UNIT 올리기 · 202612/20261222a D3 · D4)
녹음 유닛 — node 마다 하나(정:IMPL-OPS-REC-UNIT · role = "rec" · Handle addr = --grpc-listen · 녹음 계정 ox_k_rec — 유닛이 이 계정으로 /auth/token 을 스스로 부른다) · [data] root = {DATA_ROOT} — 2층 하네스는 회차마다 이 자리를 ~/oxlens-data/runs/<회차 ID>/ 로 가리키는 링크로 바꾼다(20261118v §8)
"""
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
N = int(sys.argv[1]) if len(sys.argv) > 1 else 3
NS = "oxdev"
HUB_BASE = 1974
LOG_ROOT = "/tmp/oxlens"
DATA_ROOT = f"{LOG_ROOT}/data"
FILE_ROOT = f"{LOG_ROOT}/files"

AUTH = '''
[hub.auth]
jwt_secret = "change-me-in-production"

[[hub.auth.api_keys]]
key = "ox_k_demo"
secret = "ox_s_demo"
name = "demo"
participant_types = [0, 1, 2]
hidden_allowed = true
ops_allowed = true
hook_allowed = true

[[hub.auth.api_keys]]
key = "ox_k_limited"
secret = "ox_s_limited"
name = "limited"
participant_types = [0]
hidden_allowed = false
ops_allowed = false
hook_allowed = false

[[hub.auth.api_keys]]
key = "ox_3rd"
secret = "ox_s_3rd"
name = "3rd"
participant_types = [0]
hidden_allowed = false
ops_allowed = false
hook_allowed = true
subscribe = ["", "talk"]
facts = ["*"]

[[hub.auth.api_keys]]
key = "ox_hook"
secret = "ox_s_hook"
name = "hook"
participant_types = [0]
hidden_allowed = false
ops_allowed = false
hook_allowed = true
facts = ["*"]

[[hub.auth.api_keys]]
key = "ox_k_rec"
secret = "ox_s_rec"
name = "rec"
participant_types = [1]
hidden_allowed = true
ops_allowed = false
hook_allowed = false

[[hub.auth.api_keys]]
key = "ox_k_bot"
secret = "ox_s_bot"
name = "bot"
participant_types = [2]
hidden_allowed = false
ops_allowed = false
hook_allowed = false
'''

WEBHOOK_SINK = "http://127.0.0.1:19790/hook"
WEBHOOK_SECRET = "whsec_b3hsZW5zLWRldi13ZWJob29rLXNlY3JldC0zMmJ5dGU="


def node_name(i: int) -> str:
    return f"node-{chr(ord('a') + i)}"


for i in range(N):
    me = node_name(i)
    connect = [f'"tcp/127.0.0.1:{7447 + j}"' for j in range(N) if j != i]
    logs = f"{LOG_ROOT}/{me}"
    file_base = "" if i == 0 else f'file_base = ["http://127.0.0.1:{HUB_BASE}/media"]\n'
    file_table = f'\n[file]\ndriver = "local"\nbase = "{FILE_ROOT}"\n' if i == 0 else ""
    body = f'''[hub]
listen = "127.0.0.1:{HUB_BASE + i}"
base_path = "/media"
log_dir = "{logs}"
log_socket = "{logs}/log.sock"
{AUTH}
[[unit]]
id = "log-{me}"
kind = "inproc"
order = 1
role = "log"

[[unit]]
id = "{me}"
kind = "process"
order = 1
role = "sfu"
addr = "127.0.0.1:{50061 + i}"
cmd = ["./target/debug/oxsfud", "--grpc-listen", "127.0.0.1:{50061 + i}", "--udp-port", "{20000 + i}", "--tcp-port", "{20000 + i}", "--policy", "policy.toml", "--public-ip", "auto"]

[[unit]]
id = "rec-{me}"
kind = "process"
order = 3
role = "rec"
addr = "127.0.0.1:{50161 + i}"
cmd = ["./target/debug/oxtapd", "--grpc-listen", "127.0.0.1:{50161 + i}"]
api_key = "ox_k_rec"

[[unit]]
id = "bot-{me}"
kind = "process"
order = 3
role = "bot"
addr = "127.0.0.1:{50261 + i}"
cmd = ["./target/debug/oxbotd", "--grpc-listen", "127.0.0.1:{50261 + i}"]
api_key = "ox_k_bot"

[data]
root = "{DATA_ROOT}"
{file_base}
[bus]
listen = ["tcp/127.0.0.1:{7447 + i}"]
connect = [{", ".join(connect)}]
namespace = "{NS}"

[chat]
db = "sqlite:{LOG_ROOT}/chat.db"
{file_table}
[hook]
zenoh_listen = "tls/127.0.0.1:{7547 + i}"
zenoh_cert = "dev/pki/hub.pem"
zenoh_key = "dev/pki/hub.key"
zenoh_ca = "dev/pki/ca.pem"

[[hook.webhooks]]
url = "{WEBHOOK_SINK}"
secret = "{WEBHOOK_SECRET}"
key = "ox_hook"
'''
    out = HERE / f"system.{me}.toml"
    out.write_text(body, encoding="utf-8")
    print(f"{out.name}  hub=127.0.0.1:{HUB_BASE + i}  sfu={me}@{50061 + i}  udp={20000 + i}  tcp={20000 + i}  bus={7447 + i}  zenoh=tls/127.0.0.1:{7547 + i}")
