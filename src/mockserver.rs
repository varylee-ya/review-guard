//! 本地调试用「模拟审核服务」
//!
//! 用法：`review-guard.exe --mock-server [端口]`（默认 8765）
//!
//! 提供：
//!   GET  /api/ping                  健康检查，返回 OK
//!   GET  /api/state                 返回当前全部任务（页面刷新时调用，同时消除“待刷新”计数）
//!   GET  /api/pending               只返回后台新增待刷新数量与下一条任务倒计时
//!   POST /api/tasks/add             后台新增一条任务（页面「后台加一条」按钮）
//!   POST /api/tasks/remove          处理掉一条任务，body: {"id":"..."}
//!   GET  /debug/mock-review-page.html  模拟审核页（内嵌，无需额外文件）
//!   GET  /                          302 跳转到 /debug/mock-review-page.html
//!
//! 任务保存在服务端内存里：页面无论被程序刷新多少次，后台任务都会按 30~60 秒的间隔继续产生；
//! 关闭服务窗口即停止并清空。

use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PAGE: &str = include_str!("../debug/mock-review-page.html");

const TYPES: &[&str] = &["内容审核", "资质审核", "举报处理", "用户申诉", "广告复核"];
const TITLES: &[&str] = &[
    "用户发布的图文内容待复核",
    "商家资质材料提交待审核",
    "举报：疑似违规营销信息",
    "用户申诉：账号受限请求复核",
    "广告素材合规性检查",
    "评论区敏感词命中待判定",
];
const SUBMITTERS: &[&str] = &["张伟", "李娜", "王强", "陈静", "刘洋", "赵敏", "随机用户"];

#[derive(Clone, Serialize)]
struct Task {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    title: String,
    submitter: String,
    /// 创建时间（Unix 毫秒），页面按本地时区格式化显示
    created_at: u64,
}

struct State {
    tasks: Vec<Task>,
    seen: HashSet<String>,
    seq: u32,
    next_at: Instant,
    rng: u64,
}

impl State {
    fn new() -> Self {
        let now_nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x1234_5678);
        let mut s = State {
            tasks: Vec::new(),
            seen: HashSet::new(),
            seq: 0,
            next_at: Instant::now(), // 由首个 schedule 设置
            rng: now_nanos | 1,
        };
        // 初始给两条任务，页面一打开就能看到内容
        for _ in 0..2 {
            let t = s.make_task();
            s.tasks.push(t);
        }
        s.reschedule_next();
        s
    }

    fn rand(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn reschedule_next(&mut self) {
        let secs = 30 + self.rand() % 31; // 30~60 秒
        self.next_at = Instant::now() + Duration::from_secs(secs);
    }

    fn make_task(&mut self) -> Task {
        self.seq += 1;
        let created_at = now_ms();
        // 任务编号按北京时间（UTC+8）取日期，格式 SHYYYYMMDD-NN
        let local_secs = created_at / 1000 + 8 * 3600;
        let (y, m, d) = civil_from_days((local_secs / 86400) as i64);
        let id = format!("SH{:04}{:02}{:02}-{:02}", y, m, d, self.seq);
        let kind = TYPES[(self.rand() % TYPES.len() as u64) as usize].to_string();
        let title = TITLES[(self.rand() % TITLES.len() as u64) as usize].to_string();
        let submitter = SUBMITTERS[(self.rand() % SUBMITTERS.len() as u64) as usize].to_string();
        Task {
            id,
            kind,
            title,
            submitter,
            created_at,
        }
    }

    fn unseen(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| !self.seen.contains(&t.id))
            .count()
    }

    fn next_in_secs(&self) -> u64 {
        self.next_at
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .ceil() as u64
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 由 1970-01-01 起的天数换算公历年月日（Howard Hinnant 算法）
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

fn lock(state: &Arc<Mutex<State>>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn spawn_generator(state: Arc<Mutex<State>>) {
    thread::spawn(move || loop {
        let wait = {
            let st = lock(&state);
            st.next_at.saturating_duration_since(Instant::now())
        };
        if !wait.is_zero() {
            thread::sleep(wait);
        }
        let mut st = lock(&state);
        if Instant::now() >= st.next_at {
            let t = st.make_task();
            st.tasks.insert(0, t);
            st.reschedule_next();
        }
    });
}

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        ctype,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn respond_json(stream: &mut TcpStream, value: &serde_json::Value) {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    respond(stream, "200 OK", "application/json; charset=utf-8", &body);
}

fn handle(mut stream: TcpStream, state: Arc<Mutex<State>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_len: usize = 0;

    loop {
        if let Some(pos) = header_end {
            if buf.len() >= pos + 4 + content_len {
                break;
            }
        }
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if header_end.is_none() {
                    if let Some(pos) = find_bytes(&buf, b"\r\n\r\n") {
                        header_end = Some(pos);
                        let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
                        for line in head.lines() {
                            if let Some(v) = line.strip_prefix("content-length:") {
                                content_len = v.trim().parse().unwrap_or(0).min(64 * 1024);
                            }
                        }
                    }
                }
                if buf.len() > 128 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }

    let Some(hpos) = header_end else {
        respond(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", b"bad request");
        return;
    };

    let head = String::from_utf8_lossy(&buf[..hpos]).to_string();
    let mut lines = head.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/");
    let body_start = hpos + 4;
    let body = if buf.len() >= body_start + content_len {
        &buf[body_start..body_start + content_len]
    } else {
        &[][..]
    };

    match (method, path) {
        ("GET", "/api/ping") => respond(&mut stream, "200 OK", "text/plain; charset=utf-8", b"OK"),
        ("GET", "/") | ("GET", "/index.html") => {
            let head = "HTTP/1.1 302 Found\r\nLocation: /debug/mock-review-page.html\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.flush();
        }
        ("GET", "/debug/mock-review-page.html") | ("GET", "/mock-review-page.html") => {
            respond(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                PAGE.as_bytes(),
            );
        }
        ("GET", "/favicon.ico") => respond(&mut stream, "204 No Content", "image/x-icon", b""),
        ("GET", "/api/state") => {
            let mut st = lock(&state);
            let new_on_load = st.unseen();
            let tasks = st.tasks.clone();
            st.seen = tasks.iter().map(|t| t.id.clone()).collect();
            let next_in = st.next_in_secs();
            let unseen = st.unseen();
            drop(st);
            respond_json(
                &mut stream,
                &serde_json::json!({
                    "tasks": tasks,
                    "unseen": unseen,
                    "new_on_load": new_on_load,
                    "next_in": next_in,
                }),
            );
        }
        ("GET", "/api/pending") => {
            let st = lock(&state);
            let unseen = st.unseen();
            let next_in = st.next_in_secs();
            drop(st);
            respond_json(
                &mut stream,
                &serde_json::json!({ "unseen": unseen, "next_in": next_in }),
            );
        }
        ("POST", "/api/tasks/add") => {
            let mut st = lock(&state);
            let t = st.make_task();
            st.tasks.insert(0, t);
            let unseen = st.unseen();
            let next_in = st.next_in_secs();
            drop(st);
            respond_json(
                &mut stream,
                &serde_json::json!({ "ok": true, "unseen": unseen, "next_in": next_in }),
            );
        }
        ("POST", "/api/tasks/remove") => {
            let req: serde_json::Value = serde_json::from_slice(body).unwrap_or(serde_json::json!({}));
            let id = req.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mut st = lock(&state);
            st.tasks.retain(|t| t.id != id);
            st.seen.remove(&id);
            let tasks = st.tasks.clone();
            let unseen = st.unseen();
            drop(st);
            respond_json(
                &mut stream,
                &serde_json::json!({ "ok": true, "tasks": tasks, "unseen": unseen }),
            );
        }
        ("GET", "/api/reset") => {
            let mut st = lock(&state);
            st.tasks.clear();
            st.seen.clear();
            st.seq = 0;
            for _ in 0..2 {
                let t = st.make_task();
                st.tasks.push(t);
            }
            st.reschedule_next();
            let tasks = st.tasks.clone();
            drop(st);
            respond_json(&mut stream, &serde_json::json!({ "ok": true, "tasks": tasks }));
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain; charset=utf-8", b"not found"),
    }
}

/// 启动模拟审核服务（阻塞运行，直到进程退出）
pub fn run(port: u16) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .with_context(|| format!("无法监听 127.0.0.1:{}（端口可能已被占用）", port))?;
    let url = format!("http://127.0.0.1:{}/debug/mock-review-page.html", port);
    println!("=== 审核测试服务（模拟审核任务）===");
    println!("[测试服务] 页面地址: {}", url);
    println!("[测试服务] 后台每 30~60 秒自动新增一条待审任务，刷新页面后可见");
    println!("[测试服务] 按 Ctrl+C 或关闭本窗口即停止服务");

    let state = Arc::new(Mutex::new(State::new()));
    spawn_generator(state.clone());

    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let st = state.clone();
                thread::spawn(move || handle(stream, st));
            }
            Err(e) => eprintln!("[测试服务] 连接出错: {}", e),
        }
    }
    Ok(())
}
