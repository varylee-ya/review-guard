//! CDP（Chrome DevTools Protocol）客户端
//!
//! 轻量 WebSocket + JSON-RPC 实现，只用到：
//!   1. http://127.0.0.1:<port>/json/list 发现目标标签页
//!   2. Page.reload 刷新页面并等待 Page.loadEventFired（失败则回退轮询 readyState）
//!   3. Runtime.evaluate 注入 JS 读取任务

use crate::config::ExtractMode;
use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    connect_async, tungstenite::protocol::Message, MaybeTlsStream, WebSocketStream,
};

const MAX_PENDING_EVENTS: usize = 128;

/// /json/list 返回的单个标签页信息（只取需要的字段）
#[derive(Debug, Clone, Deserialize)]
struct TargetInfo {
    #[serde(default)]
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(rename = "webSocketDebuggerUrl", default)]
    ws_url: String,
}

pub struct CdpClient {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    pending_events: VecDeque<Value>,
    /// 各 frame 当前的默认执行上下文：frameId -> contextId
    contexts: HashMap<String, i64>,
    /// 上次识别到任务所在的 frame 及其地址（页面暂时读不到任务时仍刷新正确的内嵌页）
    last_task_frame_id: Option<String>,
    last_task_href: String,
    /// 未检测到审核页面时是否已打印过提示（避免每轮重复输出）
    no_review_logged: bool,
    /// 当前是浏览器「无法访问此网站」错误页时是否已打印过提示
    net_error_logged: bool,
}

/// 一个 frame 的执行上下文
#[derive(Debug, Clone)]
pub struct FrameContext {
    pub frame_id: String,
    pub context_id: i64,
}

/// 所有 frame 探测后的结果
struct FrameProbe {
    value: Value,
    /// 识别到任务/列表页所在的 frame；没有则为 None
    frame: Option<FrameContext>,
    /// 该 frame 是否顶层页面
    is_top: bool,
    href: String,
    /// 成功评估的 frame 数（>1 说明页面含 iframe）
    frame_count: usize,
}

impl CdpClient {
    /// 连接到 Chrome 调试端口上的目标标签页。url_keyword 为空则选第一个 page 标签。
    ///
    /// 若找不到匹配的标签页且提供了 `start_url`，会自动在调试浏览器中新建标签页并导航到
    /// `start_url`（即启动时自动导航），待导航完成后接管该标签页。
    pub async fn connect(port: u16, url_keyword: &str, start_url: &str) -> Result<Self> {
        let targets = fetch_targets(port).await?;
        let pages: Vec<TargetInfo> = targets
            .iter()
            .filter(|t| t.kind == "page" && !t.ws_url.is_empty())
            .cloned()
            .collect();
        let keyword = url_keyword.trim();
        let start_url = start_url.trim();

        // 选页策略：
        // 1) 显式填了 URL 关键字（高级模式）：优先匹配关键字的标签页
        // 2) 没填关键字：优先匹配审核页地址；否则取审核页同域名的页面（可能是登录页/重定向页）；
        //    再否则取第一个非空白页面标签（“打开的第一个页面就作为任务页”）
        let mut target: Option<TargetInfo> = if !keyword.is_empty() {
            pages
                .iter()
                .find(|t| t.url.contains(keyword))
                .cloned()
                .or_else(|| {
                    if start_url.is_empty() {
                        None
                    } else {
                        same_host_page(&pages, start_url)
                    }
                })
        } else if !start_url.is_empty() {
            pages
                .iter()
                .find(|t| t.url.contains(start_url))
                .cloned()
                .or_else(|| same_host_page(&pages, start_url))
                .or_else(|| pages.iter().find(|t| !is_blank_url(&t.url)).cloned())
        } else {
            pages
                .iter()
                .find(|t| !is_blank_url(&t.url))
                .cloned()
                .or_else(|| pages.first().cloned())
        };

        // 没有可用标签页时：自动打开审核页地址（仅当设置了地址）
        if target.is_none() && !start_url.is_empty() {
            println!("[CDP] 未找到可用标签页，自动打开审核页: {}", start_url);
            let opened = open_tab(port, start_url)
                .await
                .with_context(|| format!("自动打开审核页失败: {}", start_url))?;

            let mut last_targets: Vec<TargetInfo> = Vec::new();
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let ts = match fetch_targets(port).await {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let matched = if keyword.is_empty() {
                    ts.iter()
                        .filter(|t| t.kind == "page" && !t.ws_url.is_empty())
                        .find(|t| {
                            t.url.contains(start_url)
                                || same_host_of(&t.url, start_url)
                                || (!opened.id.is_empty() && t.id == opened.id)
                        })
                        .cloned()
                } else {
                    find_target(&ts, keyword)
                };
                if let Some(t) = matched {
                    target = Some(t);
                    break;
                }
                last_targets = ts;
            }

            // 关键字可能因跳转到登录页而暂不匹配：若新建的标签页还在，就直接接管它
            if target.is_none() {
                target = last_targets
                    .iter()
                    .find(|t| {
                        t.kind == "page"
                            && !t.ws_url.is_empty()
                            && (opened.id.is_empty() || t.id == opened.id)
                    })
                    .cloned();
                if target.is_some() && !keyword.is_empty() {
                    println!(
                        "[CDP] 已打开审核页，但当前地址暂未匹配关键字 {:?}（可能跳到了登录页），先接管该标签页等待登录",
                        keyword
                    );
                }
            }
            if target.is_none() && !opened.ws_url.is_empty() {
                target = Some(opened);
            }
        }

        let target = target.ok_or_else(|| {
            anyhow!(
                "未找到可用的页面标签（当前 URL 关键字={:?}）。当前标签页：\n{}\n提示：可在设置窗口填写「审核页地址」，程序启动时会自动打开浏览器并进入该页面；也可以在打开的浏览器中进入审核页后保持该页面为第一个标签页。",
                keyword,
                pages
                    .iter()
                    .map(|t| format!("  - {} | {}", t.title, t.url))
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        })?;

        let (ws, _) = connect_async(&target.ws_url)
            .await
            .with_context(|| format!("连接标签页 WebSocket 失败: {}", target.ws_url))?;

        let mut client = Self {
            ws,
            next_id: 1,
            pending_events: VecDeque::new(),
            contexts: HashMap::new(),
            last_task_frame_id: None,
            last_task_href: String::new(),
            no_review_logged: false,
            net_error_logged: false,
        };
        // 开启 Page 域，才能收到 Page.loadEventFired
        let _ = client.call("Page.enable", json!({})).await;
        // 开启 Runtime 域：Chrome 会立刻上报所有现存 frame 的执行上下文，用于 iframe 内的任务识别
        let _ = client.call("Runtime.enable", json!({})).await;
        client.drain_events(Duration::from_millis(250)).await;
        Ok(client)
    }

    /// 读取下一条 JSON 消息（文本帧），忽略二进制帧，自动应答 Ping
    async fn next_message(&mut self, timeout: Duration) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(anyhow!("等待 CDP 消息超时"));
            }
            let msg = tokio::time::timeout(remaining, self.ws.next())
                .await
                .map_err(|_| anyhow!("等待 CDP 消息超时"))?
                .ok_or_else(|| anyhow!("CDP WebSocket 连接已关闭"))??;

            match msg {
                Message::Text(text) => {
                    let v: Value =
                        serde_json::from_str(&text).context("解析 CDP 响应失败")?;
                    return Ok(v);
                }
                Message::Ping(p) => {
                    self.ws.send(Message::Pong(p)).await.ok();
                }
                Message::Close(_) => return Err(anyhow!("CDP WebSocket 已被关闭")),
                _ => continue,
            }
        }
    }

    fn push_event(&mut self, v: Value) {
        self.apply_context_event(&v);
        if self.pending_events.len() >= MAX_PENDING_EVENTS {
            self.pending_events.pop_front();
        }
        self.pending_events.push_back(v);
    }

    /// 维护 frameId -> 默认执行上下文 的映射（Runtime 域事件）
    fn apply_context_event(&mut self, v: &Value) {
        match v.get("method").and_then(|m| m.as_str()) {
            Some("Runtime.executionContextCreated") => {
                if let Some(ctx) = v.pointer("/params/context") {
                    let aux = ctx.get("auxData");
                    let is_default = aux
                        .and_then(|a| a.get("isDefault"))
                        .and_then(|b| b.as_bool())
                        .unwrap_or(false);
                    if is_default {
                        if let (Some(id), Some(fid)) = (
                            ctx.get("id").and_then(|x| x.as_i64()),
                            aux.and_then(|a| a.get("frameId")).and_then(|x| x.as_str()),
                        ) {
                            self.contexts.insert(fid.to_string(), id);
                        }
                    }
                }
            }
            Some("Runtime.executionContextDestroyed") => {
                if let Some(id) = v
                    .pointer("/params/executionContextId")
                    .and_then(|x| x.as_i64())
                {
                    self.contexts.retain(|_, cid| *cid != id);
                }
            }
            _ => {}
        }
    }

    /// 读取并丢弃已到达的事件一小段时间，使 contexts 映射保持最新
    async fn drain_events(&mut self, max: Duration) {
        let deadline = tokio::time::Instant::now() + max;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match self.next_message(remaining).await {
                Ok(v) => {
                    if v.get("method").is_some() {
                        self.push_event(v);
                    }
                }
                Err(_) => break,
            }
        }
    }

    /// 发送一个轻量命令，借读取其响应的过程把此前排队的 frame 上下文事件收进映射
    async fn pump_events(&mut self) {
        let _ = self.call("Browser.getVersion", json!({})).await;
    }

    fn context_list(&self) -> Vec<FrameContext> {
        let mut list: Vec<FrameContext> = self
            .contexts
            .iter()
            .map(|(fid, cid)| FrameContext {
                frame_id: fid.clone(),
                context_id: *cid,
            })
            .collect();
        list.sort_by_key(|c| c.context_id);
        list
    }

    /// 发送一条 CDP 命令并等待对应 id 的响应（期间收到的事件暂存到队列）
    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;

        let req = json!({ "id": id, "method": method, "params": params });
        self.ws
            .send(Message::Text(req.to_string()))
            .await
            .context("发送 CDP 命令失败")?;

        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            let v = self.next_message(remaining).await?;
            if v.get("id").and_then(|x| x.as_u64()) != Some(id) {
                // 事件消息，暂存供 wait_for_event 使用
                if v.get("method").is_some() {
                    self.push_event(v);
                }
                continue;
            }
            if let Some(err) = v.get("error") {
                return Err(anyhow!("CDP 命令 {} 返回错误: {}", method, err));
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// 等待指定 CDP 事件（先查暂存队列）
    async fn wait_for_event(&mut self, method: &str, timeout: Duration) -> Result<()> {
        if let Some(pos) = self
            .pending_events
            .iter()
            .position(|v| v.get("method").and_then(|m| m.as_str()) == Some(method))
        {
            self.pending_events.remove(pos);
            return Ok(());
        }
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(anyhow!("等待事件 {} 超时", method));
            }
            let v = self.next_message(remaining).await?;
            if v.get("method").and_then(|m| m.as_str()) == Some(method) {
                return Ok(());
            }
            if v.get("method").is_some() {
                self.push_event(v);
            }
        }
    }

    /// 刷新页面并等待加载完成。优先等 Page.loadEventFired；旧浏览器不支持时回退轮询 readyState。
    pub async fn reload_and_wait(&mut self, timeout_secs: u64) -> Result<()> {
        self.call("Page.reload", json!({ "ignoreCache": false }))
            .await
            .context("刷新页面失败")?;
        match self
            .wait_for_event("Page.loadEventFired", Duration::from_secs(timeout_secs))
            .await
        {
            Ok(()) => {
                // load 事件后给页面异步渲染留一点时间
                tokio::time::sleep(Duration::from_millis(200)).await;
                Ok(())
            }
            Err(_) => self.wait_until_ready(timeout_secs).await,
        }
    }

    /// 注入 JS 表达式并返回其结果值（returnByValue）。默认在顶层页面执行。
    pub async fn evaluate(&mut self, expression: &str) -> Result<Value> {
        self.evaluate_in(expression, None).await
    }

    /// 在指定的执行上下文（可指定 iframe 的 frame）中执行 JS
    async fn evaluate_in(&mut self, expression: &str, context_id: Option<i64>) -> Result<Value> {
        let mut params = json!({
            "expression": expression,
            "returnByValue": true,
            "awaitPromise": true,
        });
        if let Some(id) = context_id {
            params["contextId"] = json!(id);
        }
        let result = self.call("Runtime.evaluate", params).await?;

        if let Some(details) = result.get("exceptionDetails") {
            return Err(anyhow!("页面脚本执行异常: {}", details));
        }
        Ok(result
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    /// 在所有 frame 中执行 JS，返回所有成功的结果（附带所在上下文）
    async fn evaluate_all_frames(&mut self, expression: &str) -> Vec<(FrameContext, Value)> {
        self.pump_events().await;
        let ctxs = self.context_list();
        let mut out = Vec::new();
        for c in ctxs {
            if let Ok(v) = self.evaluate_in(expression, Some(c.context_id)).await {
                out.push((c, v));
            }
        }
        out
    }

    /// 是否任意一个 frame 满足该 JS 条件（用于跨 iframe 判断登录页等）
    pub async fn any_frame_matches(&mut self, expression: &str) -> bool {
        let results = self.evaluate_all_frames(expression).await;
        let mut any = results
            .iter()
            .any(|(_, v)| matches!(v, Value::Bool(true)));
        if !any && results.is_empty() {
            any = matches!(self.evaluate(expression).await, Ok(Value::Bool(true)));
        }
        any
    }

    /// 在所有 frame 中运行任务提取脚本，选出识别到任务/列表页的那个 frame
    async fn probe_frames(&mut self, js: &str) -> Result<FrameProbe> {
        let results = self.evaluate_all_frames(js).await;
        if results.is_empty() {
            // 没有上下文信息（或全部执行失败）：退回顶层页面
            let v = self.evaluate(js).await?;
            return Ok(FrameProbe {
                is_top: v.get("top").and_then(|x| x.as_bool()).unwrap_or(true),
                href: v
                    .get("href")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                frame: None,
                frame_count: 0,
                value: v,
            });
        }

        let frame_count = results.len();
        let mut best: Option<(i64, FrameProbe)> = None;
        let mut net_err: Option<Value> = None;
        for (ctx, v) in results {
            if !v.is_object() {
                continue;
            }
            if is_net_error(&v) {
                if net_err.is_none() {
                    net_err = Some(v);
                }
                continue;
            }
            let score = frame_score(&v);
            if score <= 0 {
                continue;
            }
            let candidate = FrameProbe {
                is_top: v.get("top").and_then(|x| x.as_bool()).unwrap_or(false),
                href: v
                    .get("href")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                frame: Some(ctx),
                frame_count,
                value: v,
            };
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, candidate));
            }
        }

        match best {
            Some((_, mut p)) => {
                p.frame_count = frame_count;
                Ok(p)
            }
            None => Ok(FrameProbe {
                value: net_err.unwrap_or_else(
                    || json!({"ids": [], "count": 0, "auto": "none", "rows": 0}),
                ),
                frame: None,
                is_top: true,
                href: String::new(),
                frame_count,
            }),
        }
    }

    fn remember_task_frame(&mut self, probe: &FrameProbe) {
        if value_count(&probe.value) > 0 {
            if let Some(f) = &probe.frame {
                self.last_task_frame_id = Some(f.frame_id.clone());
                self.last_task_href = probe.href.clone();
            }
        }
    }

    /// 只刷新指定的内嵌 iframe，保留外层页面（例如系统的标签页/菜单状态）
    async fn reload_frame(&mut self, frame: &FrameContext) -> Result<Option<FrameContext>> {
        // 用 setTimeout 让 evaluate 先返回，再触发该 frame 自身的刷新
        let _ = self
            .evaluate_in(
                "setTimeout(function(){ location.reload(); }, 0); true",
                Some(frame.context_id),
            )
            .await;

        // 等同一 frameId 的新执行上下文出现
        let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
        let mut new_ctx: Option<FrameContext> = None;
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(150)).await;
            self.pump_events().await;
            if let Some(cid) = self.contexts.get(&frame.frame_id).cloned() {
                if cid != frame.context_id {
                    new_ctx = Some(FrameContext {
                        frame_id: frame.frame_id.clone(),
                        context_id: cid,
                    });
                    break;
                }
            }
        }
        let new_ctx = match new_ctx {
            Some(c) => c,
            None => return Ok(None),
        };

        // 等新文档加载完成
        let deadline2 = tokio::time::Instant::now() + Duration::from_secs(6);
        loop {
            match self
                .evaluate_in("document.readyState", Some(new_ctx.context_id))
                .await
            {
                Ok(Value::String(ref s)) if s == "complete" => break,
                _ => {}
            }
            if tokio::time::Instant::now() >= deadline2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        // 给表格异步请求留出渲染时间
        tokio::time::sleep(Duration::from_millis(350)).await;
        Ok(Some(new_ctx))
    }

    /// 刷新并提取任务快照值：
    /// - 任务列表在 iframe 中时只刷新该 iframe（不破坏外层标签页状态）
    /// - 普通页面（无 iframe）仍按整页刷新
    pub async fn refresh_and_extract(&mut self, js: &str) -> Result<Value> {
        let probe = self.probe_frames(js).await?;
        // 浏览器「无法访问此网站」错误页：不是审核页面，不计任务、不刷新
        if is_net_error(&probe.value) {
            if !self.net_error_logged {
                println!("[监测] 页面暂无法访问（浏览器错误页），不读取任务、不刷新页面");
                self.net_error_logged = true;
            }
            return Ok(probe.value);
        }
        self.net_error_logged = false;
        self.remember_task_frame(&probe);
        let pre_count = value_count(&probe.value);
        let frame_count = probe.frame_count;

        // 本轮是否检测到审核页面：识别到任务、或识别为任务列表/审核页（strong）。
        // 手动选择器模式下选择器匹配不到任务时，只要仍停留在上次的审核页（或尚未记录）也算。
        let selector_mode = probe
            .value
            .get("auto")
            .and_then(|x| x.as_str())
            == Some("selector");
        let looks_like_review = probe.frame.is_some()
            || pre_count > 0
            || (selector_mode
                && (self.last_task_href.is_empty() || probe.href == self.last_task_href));
        if looks_like_review {
            self.no_review_logged = false;
        } else if !self.no_review_logged {
            println!("[监测] 未检测到审核页面，本轮不刷新页面");
            self.no_review_logged = true;
        }

        // 1) 列表位于内嵌 iframe：只刷新该 iframe
        if let Some(frame) = probe.frame.clone() {
            if !probe.is_top {
                let same_as_last = match &self.last_task_frame_id {
                    Some(fid) => {
                        *fid == frame.frame_id
                            && (self.last_task_href.is_empty() || self.last_task_href == probe.href)
                    }
                    None => true,
                };
                if pre_count > 0 || same_as_last {
                    if let Ok(Some(_)) = self.reload_frame(&frame).await {
                        let mut after = self.probe_frames(js).await?;
                        // 原本有任务、刷新后暂时为 0：可能是表格异步数据还没渲染，稍等重读
                        if pre_count > 0 {
                            for _ in 0..3 {
                                if value_count(&after.value) > 0 {
                                    break;
                                }
                                tokio::time::sleep(Duration::from_millis(350)).await;
                                after = self.probe_frames(js).await?;
                            }
                        }
                        self.remember_task_frame(&after);
                        return Ok(after.value);
                    }
                }
                return Ok(probe.value);
            }
        }

        // 2) 普通页面（无 iframe）：仅当检测到审核页面时才整页刷新；
        //    没有检测到审核页面（停留在其他页面）不刷新，避免打断用户操作
        if frame_count <= 1 {
            if !looks_like_review {
                return Ok(probe.value);
            }
            self.reload_and_wait(15).await?;
            let after = self.probe_frames(js).await?;
            self.remember_task_frame(&after);
            return Ok(after.value);
        }

        // 3) 页面含 iframe 但当前没识别到任务：优先刷新上次的任务帧，
        //    且只在其仍停留于原列表地址时刷新（避免打断用户正在操作的其他页面）
        if let Some(fid) = self.last_task_frame_id.clone() {
            if let Some(cid) = self.contexts.get(&fid).cloned() {
                let frame = FrameContext {
                    frame_id: fid,
                    context_id: cid,
                };
                let cur_href = self
                    .evaluate_in("String(location.href)", Some(cid))
                    .await
                    .ok()
                    .and_then(|v| v.as_str().map(|s| s.to_string()))
                    .unwrap_or_default();
                if self.last_task_href.is_empty() || cur_href == self.last_task_href {
                    if let Ok(Some(_)) = self.reload_frame(&frame).await {
                        let mut after = self.probe_frames(js).await?;
                        if value_count(&after.value) == 0 {
                            tokio::time::sleep(Duration::from_millis(350)).await;
                            after = self.probe_frames(js).await?;
                        }
                        self.remember_task_frame(&after);
                        return Ok(after.value);
                    }
                }
            }
        }
        Ok(probe.value)
    }

    /// 轮询 document.readyState 直到 complete
    pub async fn wait_until_ready(&mut self, timeout_secs: u64) -> Result<()> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs);
        loop {
            let state = self.evaluate("document.readyState").await?;
            if state.as_str() == Some("complete") {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(anyhow!("等待页面加载完成超时"));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
}

/// 判断 CDP 调试端口是否已就绪。
/// 先用短超时探测 TCP，避免 Windows 上连接未监听端口耗时约 2 秒导致等待循环被拖慢。
pub async fn cdp_reachable(port: u16) -> bool {
    match tokio::time::timeout(
        Duration::from_millis(400),
        TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    {
        Ok(Ok(_)) => {}
        _ => return false,
    }
    let url = format!("http://127.0.0.1:{}/json/version", port);
    match tokio::time::timeout(Duration::from_millis(1000), http_get(&url)).await {
        Ok(Ok(body)) => body.contains("Browser"),
        _ => false,
    }
}

fn is_blank_url(url: &str) -> bool {
    let u = url.trim();
    u.is_empty()
        || u.starts_with("about:")
        || u.starts_with("chrome://")
        || u.starts_with("edge://")
        || u.starts_with("devtools://")
}

fn host_of(url: &str) -> String {
    let rest = match url.find("://") {
        Some(i) => &url[i + 3..],
        None => return String::new(),
    };
    let auth = rest.split('/').next().unwrap_or("");
    auth.split('@').last().unwrap_or(auth).split(':').next().unwrap_or("").to_ascii_lowercase()
}

fn same_host_of(url: &str, base: &str) -> bool {
    let a = host_of(url);
    let b = host_of(base);
    !a.is_empty() && a == b
}

/// 在页面列表中找与审核页同域名、且不是空白页的标签（通常是登录页或重定向目标）
fn same_host_page(pages: &[TargetInfo], start_url: &str) -> Option<TargetInfo> {
    pages
        .iter()
        .find(|t| !is_blank_url(&t.url) && same_host_of(&t.url, start_url))
        .cloned()
}

/// 极简 HTTP GET（仅用于本地 CDP 端点）。
/// 注意：Chrome 的 /json/list 会返回 Content-Length 但不主动关闭连接，
/// 因此必须按长度读取，不能 read_to_end 等 EOF。同时支持 chunked。
async fn fetch_targets(port: u16) -> Result<Vec<TargetInfo>> {
    let url = format!("http://127.0.0.1:{}/json/list", port);
    let body = http_get(&url).await.with_context(|| {
        format!(
            "无法访问 CDP 端口 {}，请确认浏览器已用 --remote-debugging-port={} 启动",
            port, port
        )
    })?;
    let targets: Vec<TargetInfo> =
        serde_json::from_str(&body).context("解析 CDP /json/list 响应失败")?;
    Ok(targets)
}

fn find_target(targets: &[TargetInfo], url_keyword: &str) -> Option<TargetInfo> {
    targets
        .iter()
        .find(|t| {
            t.kind == "page"
                && !t.ws_url.is_empty()
                && (url_keyword.is_empty() || t.url.contains(url_keyword))
        })
        .cloned()
}

/// 在调试浏览器中新建标签页并导航到指定地址。
/// Chrome 111+ 的 /json/new 只接受 PUT 方法。
async fn open_tab(port: u16, start_url: &str) -> Result<TargetInfo> {
    let url = format!("http://127.0.0.1:{}/json/new?{}", port, url_encode(start_url));
    let body = http_request("PUT", &url).await?;
    if let Ok(t) = serde_json::from_str::<TargetInfo>(&body) {
        if !t.ws_url.is_empty() {
            return Ok(t);
        }
    }
    Ok(TargetInfo {
        id: String::new(),
        kind: "page".to_string(),
        url: String::new(),
        title: String::new(),
        ws_url: String::new(),
    })
}

/// 对查询参数做百分号编码（只保留 RFC 3986 未保留字符）
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        let keep = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~');
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

async fn http_get(url: &str) -> Result<String> {
    http_request("GET", url).await
}

async fn http_request(method: &str, url: &str) -> Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| anyhow!("仅支持 http:// 的 CDP 地址"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };

    let mut stream = TcpStream::connect(authority)
        .await
        .with_context(|| format!("连接 {} 失败", authority))?;
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
        method, path, authority
    );
    stream.write_all(req.as_bytes()).await?;

    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];

    // 1. 读到响应头结束
    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
            .await
            .map_err(|_| anyhow!("读取 CDP 响应头超时"))??;
        if n == 0 {
            return Err(anyhow!("CDP 连接提前关闭"));
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            return Err(anyhow!("CDP 响应头过大"));
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_ascii_lowercase();
    let mut body = buf[header_end + 4..].to_vec();

    // 2a. 有 Content-Length：精确读取
    if let Some(cl) = header_number(&head, "content-length") {
        while body.len() < cl {
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
                .await
                .map_err(|_| anyhow!("读取 CDP 响应体超时"))??;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&tmp[..n]);
        }
        body.truncate(cl);
        return Ok(String::from_utf8_lossy(&body).to_string());
    }

    // 2b. chunked：继续读到能完整解码为止
    if head.contains("transfer-encoding: chunked") {
        loop {
            if let Ok(text) = decode_chunked(&String::from_utf8_lossy(&body)) {
                return Ok(text);
            }
            let n = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut tmp))
                .await
                .map_err(|_| anyhow!("读取 CDP chunked 响应超时"))??;
            if n == 0 {
                return decode_chunked(&String::from_utf8_lossy(&body));
            }
            body.extend_from_slice(&tmp[..n]);
            if body.len() > 16 * 1024 * 1024 {
                return Err(anyhow!("CDP 响应体过大"));
            }
        }
    }

    // 2c. 兜底：读到关闭或短暂超时
    loop {
        match tokio::time::timeout(Duration::from_secs(2), stream.read(&mut tmp)).await {
            Ok(Ok(0)) | Err(_) => break,
            Ok(Ok(n)) => body.extend_from_slice(&tmp[..n]),
            Ok(Err(_)) => break,
        }
    }
    Ok(String::from_utf8_lossy(&body).to_string())
}

fn header_number(head_lower: &str, name: &str) -> Option<usize> {
    for line in head_lower.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim() == name {
                return v.trim().parse().ok();
            }
        }
    }
    None
}

/// 解码 chunked 响应；数据不完整时返回 Err，供调用方继续读取
fn decode_chunked(body: &str) -> Result<String> {
    let mut rest = body;
    let mut out = String::new();
    loop {
        let (size_line, after) = rest
            .split_once("\r\n")
            .ok_or_else(|| anyhow!("chunked 数据不完整"))?;
        let size_str = size_line.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_str, 16)
            .map_err(|_| anyhow!("chunked 长度解析失败: {:?}", size_line))?;
        if size == 0 {
            return Ok(out);
        }
        if after.len() < size + 2 {
            return Err(anyhow!("chunked 数据不完整"));
        }
        out.push_str(&after[..size]);
        rest = &after[size + 2..];
    }
}

/// 提取脚本返回值中的任务数
fn value_count(v: &Value) -> u64 {
    v.get("count").and_then(|x| x.as_u64()).unwrap_or(0)
}

/// 提取脚本是否报告当前页面是浏览器网络错误页
fn is_net_error(v: &Value) -> bool {
    v.get("neterr").and_then(|x| x.as_bool()).unwrap_or(false)
}

/// 给各 frame 的提取结果打分：
/// - 读到任务（count>0）最高；
/// - 没读到任务但看起来是列表页（strong）次之，用于 0 条任务时仍能找到要刷新的 iframe
fn frame_score(v: &Value) -> i64 {
    if is_net_error(v) {
        return 0;
    }
    let count = value_count(v) as i64;
    let strong = v.get("strong").and_then(|x| x.as_bool()).unwrap_or(false);
    let auto = v.get("auto").and_then(|x| x.as_str()).unwrap_or("none");
    if count > 0 {
        count * 100 + if auto == "pagination" { 10 } else { 20 }
    } else if strong {
        5
    } else {
        0
    }
}

/// 供上层使用的任务抓取结果
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TaskSnapshot {
    pub ids: Vec<String>,
    pub count: usize,
}

/// 生成注入页面的 JS：按配置返回 {ids, count}
///
/// - `ExtractMode::Auto`：自动识别任务列表（优先 data-task-id / data-id，其次按重复列表/表格行打分）
/// - `ExtractMode::Selector`：按 CSS 选择器取任务列表
pub fn build_extract_js(mode: ExtractMode, selector: &str, id_attr: &str) -> String {
    if matches!(mode, ExtractMode::Auto) {
        let attr = serde_json::to_string(id_attr.trim()).unwrap_or_else(|_| "\"\"".to_string());
        return AUTO_EXTRACT_JS.replace("__ID_ATTR__", &attr);
    }
    let sel = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".to_string());
    let attr = serde_json::to_string(id_attr).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"(function(){{
  var sel = {sel};
  var attr = {attr};
  var nerr=false; try{{
    var hh=String(location.href);
    if(hh.indexOf('chrome-error://')===0||hh.indexOf('edge-error://')===0||hh.indexOf('about:neterror')===0) nerr=true;
    else if(document.getElementById('main-frame-error')||document.getElementById('sub-frame-error')) nerr=true;
    else if(document.body && /(^|\s)neterr(\s|$)/.test(document.body.className||'')) nerr=true;
  }}catch(e){{}}
  var it0=false; try{{ it0=(window===window.top); }}catch(e){{}}
  var hf0=''; try{{ hf0=String(location.href); }}catch(e){{}}
  if(nerr) return {{ids:[],count:0,auto:'selector',top:it0,href:hf0,strong:false,neterr:true}};
  var nodes = document.querySelectorAll(sel);
  var ids = [];
  for (var i = 0; i < nodes.length; i++) {{
    var el = nodes[i];
    var id = attr ? el.getAttribute(attr) : null;
    if (!id) {{
      id = (el.textContent || '').replace(/\s+/g, ' ').trim();
    }}
    ids.push(id);
  }}
  var isTop = false; try {{ isTop = (window === window.top); }} catch (e) {{}}
  var href = ''; try {{ href = String(location.href); }} catch (e) {{}}
  return {{ ids: ids, count: nodes.length, auto: 'selector', top: isTop, href: href, strong: nodes.length > 0 }};
}})()"#,
        sel = sel,
        attr = attr
    )
}

/// 自动识别任务列表：不依赖用户填写 CSS 选择器
const AUTO_EXTRACT_JS: &str = r#"(function(){
  var attrPref = __ID_ATTR__;
  function isNetErr(){
    try{
      var h=''; try{ h=String(location.href); }catch(e){}
      if(h.indexOf('chrome-error://')===0||h.indexOf('edge-error://')===0||h.indexOf('about:neterror')===0) return true;
      if(document.getElementById('main-frame-error')||document.getElementById('sub-frame-error')) return true;
      if(document.body && /(^|\s)neterr(\s|$)/.test(document.body.className||'')) return true;
      var t=document.title||'';
      if(/无法访问此网站|无法显示此网页|网页无法打开|This site can.t be reached|This page isn.t working|ERR_[A-Z_]{3,}/.test(t)) return true;
    }catch(e){}
    return false;
  }
  function netRes(){
    var r={ids:[],count:0,auto:'none',rows:0,strong:false,neterr:true};
    r.top=false; try{ r.top=(window===window.top); }catch(e){}
    r.href=''; try{ r.href=String(location.href); }catch(e){}
    return r;
  }
  if(isNetErr()) return netRes();
  var KEY = /待审|待处理|审核|审批|复审|复核|任务|工单|申请|举报|申诉|投诉|待办|pending|review|todo/i;
  var STATE_CLS = /(^|[-_])(alt|even|odd|selected|active|hover|over|striped|stripe|zebra|highlight|current|checked|focus|disabled)($|[-_])/i;
  function vis(el){
    if(!el || el.nodeType!==1) return false;
    var s; try{ s=window.getComputedStyle(el); }catch(e){ return true; }
    if(!s || s.display==='none' || s.visibility==='hidden') return false;
    var r; try{ r=el.getBoundingClientRect(); }catch(e){ return true; }
    return r.width>1 && r.height>1;
  }
  function txt(el){
    var t = (el.innerText!==undefined ? el.innerText : el.textContent) || '';
    return t.replace(/\s+/g,' ').trim();
  }
  function inNav(el){
    try{
      return !!(el.closest && el.closest('nav,header,footer,aside,[role="navigation"],[role="banner"],[role="contentinfo"],.nav,.navbar,.sidebar,.menu,.header,.footer,.ant-menu,.el-menu,.layout-sider'));
    }catch(e){ return false; }
  }
  function validAttr(a){ return !!a && /^[A-Za-z_][A-Za-z0-9_:-]*$/.test(a); }
  function cellId(el){
    if(el.tagName !== 'TR') return null;
    var cells;
    try{ cells = el.querySelectorAll('td,th'); }catch(e){ return null; }
    for(var i=0;i<cells.length;i++){
      var td = cells[i];
      var st; try{ st = window.getComputedStyle(td); }catch(e){ st = null; }
      if(st && (st.display === 'none' || st.visibility === 'hidden')) continue;
      var rc; try{ rc = td.getBoundingClientRect(); }catch(e){ rc = null; }
      if(rc && (rc.width < 2 || rc.height < 2)) continue;
      var t = txt(td);
      if(t.length >= 5 && t.length <= 40 && /^[A-Za-z0-9][A-Za-z0-9_-]*$/.test(t) && /\d/.test(t)) return t;
    }
    return null;
  }
  function makeIds(nodes, pref){
    var ids = [];
    var attrs = ['data-task-id','data-id','data-key','data-row-key','data-item-id','data-uid','data-rid'];
    for(var i=0;i<nodes.length;i++){
      var el = nodes[i];
      var id = null;
      if(validAttr(pref) && el.getAttribute){ id = el.getAttribute(pref); }
      if(!id && el.getAttribute){
        for(var j=0;j<attrs.length;j++){
          if(el.hasAttribute(attrs[j])){ id = el.getAttribute(attrs[j]); break; }
        }
      }
      if(!id && el.querySelector){
        var inner = null;
        try{ inner = el.querySelector('[data-task-id],[data-id],[data-key],[data-row-key]'); }catch(e){}
        if(inner){
          for(var k=0;k<attrs.length;k++){
            if(inner.hasAttribute(attrs[k])){ id = inner.getAttribute(attrs[k]); break; }
          }
        }
      }
      if(id === null || id === undefined || id === ''){
        var cid = cellId(el);
        if(cid) id = cid;
      }
      if(id === null || id === undefined || id === ''){ id = txt(el).slice(0,160); }
      ids.push(String(id));
    }
    return ids;
  }
  function hasAction(el){
    try{
      return !!(el.querySelector && el.querySelector('button,a[href],input[type="button"],input[type="submit"],[role="button"],.btn,[class*="btn"],[class*="action"]'));
    }catch(e){ return false; }
  }
  function classKey(el){
    var cls = (typeof el.className === 'string' ? el.className : '').replace(/\s+/g,' ').trim();
    if(!cls) return el.tagName;
    var toks = cls.split(' ');
    var kept = [];
    for(var i=0;i<toks.length;i++){
      if(toks[i] && !STATE_CLS.test(toks[i])) kept.push(toks[i]);
    }
    if(kept.length === 0) kept = [toks[0]];
    return el.tagName + '|' + kept.join('.');
  }
  function paginationTotal(){
    try{
      var all = '';
      var sels = ['.pagination-info','.datagrid-pager','.pagination','.pager','[class*="pagination"]','[class*="pager"]'];
      for(var s=0;s<sels.length;s++){
        var els; try{ els = document.querySelectorAll(sels[s]); }catch(e){ continue; }
        for(var e=0;e<els.length && e<5;e++){
          var t = txt(els[e]);
          if(t) all += ' ' + t;
        }
      }
      if(!all) return 0;
      var m = all.match(/共\s*(\d+)\s*(?:条|笔|项|个)(?:\s*(?:记录|数据|任务|待办|工单))?/);
      if(!m) m = all.match(/共\s*(\d+)\s*(?:记录|数据|任务|待办|工单)/);
      if(!m) m = all.match(/(\d+)\s+(?:records?|items?|rows?|results?)\b/i);
      if(m){ var n = parseInt(m[1], 10); if(n > 0) return n; }
      return 0;
    }catch(e){ return 0; }
  }
  function finish(nodes, tag){
    var out = [];
    for(var i=0;i<nodes.length;i++){
      if(vis(nodes[i]) && !inNav(nodes[i])) out.push(nodes[i]);
    }
    var ids = makeIds(out, attrPref);
    var count = out.length;
    var total = paginationTotal();
    if(count > 0 && total > count){
      // 只把分页合计记到 count（托盘/提示显示总数），不混入 ids：
      // 否则合计变化（尤其处理完任务后总数减少）会被 new 模式当成“新增任务”误提醒
      count = total;
    }
    return {ids: ids, count: count, auto: tag, rows: out.length};
  }
  function meta(res){
    if(isNetErr()) return netRes();
    res.top = false; try{ res.top = (window === window.top); }catch(e){}
    res.href = ''; try{ res.href = String(location.href); }catch(e){}
    res.strong = false; try{
      if(/待办|审核|审批|复审|复核|任务|事项/.test(document.title || '')) res.strong = true;
      else if(document.querySelector('.datagrid,.el-table,.ant-table,.layui-table,[role="grid"],table.table,table[class*="table"]')) res.strong = true;
    }catch(e){}
    if((!res.count || res.count === 0)){
      var total = paginationTotal();
      if(total > 0){ res.ids = []; res.count = total; res.auto = 'pagination'; }
    }
    return res;
  }
  if(validAttr(attrPref)){
    var prefNodes;
    try{ prefNodes = document.querySelectorAll('[' + attrPref + ']'); }catch(e){ prefNodes = []; }
    if(prefNodes.length > 0){
      var rp = finish(Array.prototype.slice.call(prefNodes), 'attr:' + attrPref);
      if(rp.count > 0) return meta(rp);
    }
  }
  var explicit = document.querySelectorAll('[data-task-id]');
  if(explicit.length > 0){
    var r0 = finish(Array.prototype.slice.call(explicit), 'data-task-id');
    if(r0.count > 0) return meta(r0);
  }
  var containers = document.querySelectorAll('main,section,div,ul,ol,tbody,table');
  var best = null, bestScore = -1;
  for(var c=0;c<containers.length;c++){
    var box = containers[c];
    if(!vis(box) || inNav(box)) continue;
    var kids = [];
    for(var k=0;k<box.children.length;k++){
      var ch = box.children[k];
      if(vis(ch)) kids.push(ch);
    }
    if(kids.length === 0 || kids.length > 300) continue;
    var groups = {};
    for(var m=0;m<kids.length;m++){
      var el = kids[m];
      var key = classKey(el);
      if(!groups[key]) groups[key] = [];
      groups[key].push(el);
    }
    for(var key2 in groups){
      if(!groups.hasOwnProperty(key2)) continue;
      var items = groups[key2];
      if(items.length < 1) continue;
      var tag = items[0].tagName;
      // 跳过纯按钮/输入控件组（例如浏览器错误页、弹窗的按钮区），避免误识别为任务列表
      if(tag === 'BUTTON' || tag === 'INPUT' || tag === 'SELECT') continue;
      var act = 0, kw = 0, textOk = 0;
      for(var i=0;i<Math.min(items.length,5);i++){
        var t = txt(items[i]);
        if(t.length >= 4 && t.length <= 800) textOk++;
        if(hasAction(items[i])) act++;
        if(KEY.test(t)) kw++;
      }
      if(textOk === 0) continue;
      if(act === 0 && kw === 0) continue;
      var score = Math.min(items.length,25)*2 + act*12 + kw*8;
      if(tag === 'LI' || tag === 'TR' || tag === 'ARTICLE') score += 10;
      if(box.tagName === 'TBODY' || box.tagName === 'UL' || box.tagName === 'OL') score += 8;
      if(tag === 'DIV') score -= 4;
      if(items.length === 1 && act === 0) score -= 8;
      if(score > bestScore){ bestScore = score; best = items; }
    }
  }
  if(best && bestScore >= 14){
    var rb = finish(best, 'group');
    if(rb.count > 0) return meta(rb);
  }
  return meta({ids: [], count: 0, auto: 'none'});
})()"#;
