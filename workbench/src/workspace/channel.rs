//! 按需启动的本机标准输入输出协议。每个工作区最多一个持续会话。
//! 客户端程序在后台回复 ping，服务端只有收到相符的 pong 才能声明在线。
use super::*;
use presence::{Live, INTERVAL, TIMEOUT};
use std::{
    io::{self, BufRead},
    sync::mpsc,
    time::Instant,
};

fn verify(dir: &Path, expected: &str) -> Result<Value> {
    let w = Workspace::open(dir)?;
    if w.head.workspace_id != expected {
        return Err(err("WORKSPACE", "工作区编号不同，停止接入"));
    }
    let _active = presence::busy(dir, "read");
    query::run(&w, None, None, None, None, false)
}

fn failure(f: Fault) -> Value {
    json!({"ok":false,"code":f.code,"error":f.message})
}

pub fn connect(dir: &Path, expected: &str) -> Value {
    verify(dir, expected)
        .and_then(|mut answer| {
            presence::accessed(dir, expected, "connect")?;
            answer["connection"] = json!("verified_once");
            Ok(answer)
        })
        .unwrap_or_else(failure)
}

fn send(value: &Value) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, value).map_err(|e| err("IO", e.to_string()))?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

const MAX_LINE: u64 = 16 * 1024 * 1024;
fn lines() -> Result<mpsc::Receiver<Result<Vec<u8>>>> {
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("svx-client-input".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            loop {
                let mut buf = Vec::new();
                match input
                    .by_ref()
                    .take(MAX_LINE + 2)
                    .read_until(b'\n', &mut buf)
                {
                    Ok(0) => break,
                    Err(e) => {
                        let _ = tx.send(Err(e.into()));
                        break;
                    }
                    Ok(_) => {
                        if buf.last() == Some(&b'\n') {
                            buf.pop();
                        }
                        if buf.last() == Some(&b'\r') {
                            buf.pop();
                        }
                        if buf.len() as u64 > MAX_LINE {
                            let _ = tx.send(Err(err("LIMIT", "单条会话消息超过 16 MiB")));
                            break;
                        }
                        if tx.send(Ok(buf)).is_err() {
                            break;
                        }
                    }
                }
            }
        })?;
    Ok(rx)
}

fn serve(dir: &Path, id: &str) -> Result<()> {
    if Workspace::peek(dir)?.workspace_id != id {
        return Err(err("WORKSPACE", "工作区编号不同，停止接入"));
    }
    let rx = lines()?;
    let mut live = Live::reserve(dir, id)?;
    let mut connected = false;
    let mut watch = crate::mods::Watch::default();
    let mut token = None;
    let mut next = Instant::now();
    let mut deadline = next + TIMEOUT;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(err("TIMEOUT", "客户端心跳超时"));
        }
        if now >= next && token.is_none() {
            let key = key();
            send(
                &json!({"event":"ping","token":key,"interval_ms":INTERVAL.as_millis(),"timeout_ms":TIMEOUT.as_millis()}),
            )?;
            token = Some(key);
        }
        let until = if token.is_some() {
            deadline
        } else {
            next.min(deadline)
        };
        let raw = match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(r) => r?,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        };
        if Instant::now() >= deadline {
            return Err(err("TIMEOUT", "客户端心跳超时"));
        }
        // 控制消息很小。常规请求保留原字节，避免重序列化改变回执指纹。
        #[derive(Deserialize)]
        struct Header {
            op: String,
            token: Option<String>,
            state: Option<String>,
        }
        let msg = (raw.len() <= 1024)
            .then(|| serde_json::from_slice::<Header>(&raw).ok())
            .flatten();
        match msg.as_ref().map(|m| m.op.as_str()) {
            Some("pong") => {
                if token.is_none() || msg.as_ref().and_then(|m| m.token.as_ref()) != token.as_ref()
                {
                    return Err(err("HEARTBEAT", "心跳序号不符"));
                }
                token = None;
                let ack = Instant::now();
                next = ack + INTERVAL;
                deadline = ack + TIMEOUT;
                if !connected {
                    // 等待首个应答期间，人工可能已经更新授权或锁区。
                    let mut hello = verify(dir, id)?;
                    presence::accessed(dir, id, "session")?;
                    live.beat()?;
                    connected = true;
                    hello["event"] = json!("ready");
                    hello["connection"] = json!("live");
                    send(&hello)?;
                } else {
                    live.beat()?;
                }
            }
            Some("disconnect") => {
                drop(live);
                return send(&json!({"ok":true,"event":"disconnected"}));
            }
            _ if !connected => return Err(err("HANDSHAKE", "请先由客户端回复心跳")),
            Some("activity") => {
                match msg.as_ref().and_then(|m| m.state.as_deref()) {
                    Some("analyzing") => live.analyzing = true,
                    Some("idle") => live.analyzing = false,
                    _ => {
                        send(&failure(err("INVALID", "状态只能为 analyzing 或 idle")))?;
                        continue;
                    }
                }
                live.beat()?;
                send(&json!({"ok":true,"event":"activity","analyzing":live.analyzing}))?;
            }
            _ => send(&request::dispatch(dir, Ok(raw), Some((id, &mut watch))))?,
        }
    }
}
pub fn session(dir: &Path, id: &str) -> i32 {
    match serve(dir, id) {
        Ok(()) => 0,
        Err(f) => {
            let _ = send(&failure(f));
            2
        }
    }
}
