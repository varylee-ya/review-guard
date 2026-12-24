# 架构与通讯协议

## 整体架构

```
┌──────────────────────────────────────────────┐
│ PC（Rust，单 exe）                            │
│                                               │
│  浏览器 ← 自动启动/手动登录 --CDP--> CdpClient  │
│                              │                │
│                              v                │
│                         TaskSnapshot          │
│                              │                │
│                              v                │
│                         Detector 判断          │
│                              │                │
│         ┌───────────┬────────┼─────────┐      │
│         v           v        v         v      │
│       声音      桌面通知     托盘     SerialBridge
│                                              │
│  原生设置窗口 <-- 托盘菜单/--settings         │
└──────────────────────────────────────┼───────┘
                                       │ USB CDC 串口
                                       v
                          ┌──────────────────────┐
                          │ ESP32-C3 (MicroPython)│
                          │  解析指令 -> 多灯效    │
                          └──────────┬───────────┘
                                     │ GPIO
                                     v
                              WS2812B 灯带（12 颗）
```

## 为什么用 CDP 而不是浏览器插件或模拟登录

| 方案 | 问题 |
|---|---|
| 模拟登录 | 复杂登录机制（验证码/SSO）难以自动化，不稳定 |
| 浏览器插件 | 串口通讯（Web Serial）兼容性差、后台生命周期受限 |
| **CDP 接管已登录页面** | 人工登录一次，程序复用登录态，稳定且实现简单 |

CDP 是 Chrome 开发者工具的底层协议。浏览器以 `--remote-debugging-port` 启动后，程序通过该端口连接已登录的标签页，执行 JS 读取 DOM、刷新页面。

## 核心流程（每轮循环）

1. 检查 `config.toml` 修改时间，变化则热加载新配置（重建提示通道、更新识别脚本与触发模式）
2. 调试端口未开时按配置自动以调试模式启动浏览器（`src/browser.rs`：Chrome / Edge 可选，独立用户目录，打开审核页地址）；选页默认取审核页所在或第一个普通页面，不再要求 URL 关键字
3. 若当前页面为登录/扫码界面（URL 特征或密码输入框），跳过刷新等待手动登录
4. `Page.reload` 刷新页面（保留 Cookie 与登录态）
5. 等待 `Page.loadEventFired` 事件（最多 15 秒；不支持时回退轮询 `document.readyState`）
6. `Runtime.evaluate` 注入 JS 读取任务 ID 列表：默认 `extract_mode = auto` 自动识别（`data-task-id` 优先，其次按重复列表/表格行与操作按钮、关键词打分）；`selector` 模式才使用 CSS 选择器。程序会遍历浏览器中所有 frame（含 iframe）的执行上下文分别执行识别脚本，取识别到任务/列表的那个 frame；任务列表在 iframe 内时只对该 frame 执行 `location.reload()` 刷新，不刷新外层页面（避免丢失外层系统的标签页状态）。分页表格会读取分页合计（如“共 24 记录”）并把任务数记为合计值（合计不再作为合成任务 ID 混入 `ids`）；状态文件同时记录上次任务总数，`new` 模式下仅当出现未见过的行 ID 或总数“增加”时才提醒，处理完任务导致总数减少不会误报新增，翻页后在其它页出现的新任务也能通过总数增加触发提醒
7. `Detector` 按触发模式判断是否需要提醒
8. 触发提醒：所有勾选的通道同时执行；无任务时托盘恢复空闲、灯带全黑
9. 休眠 `refresh_interval_secs` 后进入下一轮
10. 任何 CDP 错误 → 断开连接，下一轮重连

线程模型：主线程运行托盘事件循环（Windows），监控逻辑在后台线程的 tokio 运行时中；从托盘打开设置窗口时，窗口及其 Win32 消息循环运行在单独线程中（`--settings` 则直接在主线程阻塞运行）。

## CDP 实现说明

`src/cdp.rs` 用轻量的 WebSocket + JSON-RPC 自行实现最小 CDP 子集：

- HTTP GET `/json/list` → 发现目标标签页的 WebSocket 地址（支持 chunked 响应）
- `Page.enable` → 开启页面事件
- `Page.reload` + 等待 `Page.loadEventFired` → 可靠地等页面真正加载完
- `Runtime.evaluate` → 执行 JS 读取任务

事件消息会暂存队列，不会被命令响应流程丢弃。

## 串口协议（PC ↔ ESP32）

纯文本、换行结尾，便于 MicroPython 解析。

### PC → ESP32

| 指令 | 含义 |
|---|---|
| `PING` | 心跳，ESP32 应答 `OK:PONG`；串口线程每 5 秒发一次 |
| `CFG:<count>:<speed>:<brightness>:<taskR,taskG,taskB>:<newR,newG,newB>` | 灯珠数 / 帧间隔 ms / 亮度 0-100 / 两种颜色 |
| `NEW:<count>:<effect>` | 有新任务，`count` 为新增数，`effect` 为新任务灯效名 |
| `TASK:<count>:<effect>` | 有任务待处理，`count` 为任务总数，`effect` 为有任务灯效名 |
| `TEST:<effect>[:new\|task]` | 设置窗口预览灯效（带颜色角色），4 秒后自动恢复 |
| `CLEAR` | 任务清空 → 全黑 |
| `OFF` | 手动关闭 → 全黑 |

### ESP32 → PC

| 应答 | 含义 |
|---|---|
| `OK:READY` | 固件启动完成 |
| `OK:<msg>` | 各指令应答 |

串口线程行为：

- 断线后按 `reconnect_interval_secs` 自动重连，重连成功后重发 `CFG` 与最近一次灯效状态
- 相同灯效状态不重复写入；`PING` 心跳独立持续发送
- ESP32 端超过 60 秒收不到任何指令自动全黑（PC 退出或线缆断开时的兜底）

## 提示通道

均可在设置窗口多选勾选（对应 `config.toml` 的 `alerts.*.enabled`）：

| 通道 | 实现 | 行为 |
|---|---|---|
| 声音 | `notify/sound.rs`（rodio） | 播放 wav/mp3，文件留空则内置蜂鸣；前一次未播完不叠加 |
| 桌面通知 | `notify/desktop.rs`（notify-rust） | 通知标题 + 任务数量文案 |
| 托盘 | `notify/tray.rs`（tray-icon + winit） | 空闲灰蓝 / 有任务红色，提示文字显示待处理数量；菜单：打开设置、退出 |
| 灯带 | `notify/serial.rs` | 按触发模式发送 `NEW`/`TASK` 灯效，无任务发 `CLEAR` |
| 打断屏幕保护 | `notify/power.rs`（Windows `SendInput`） | 提醒触发时若屏保运行或超过 20 秒无输入，模拟鼠标微移 + Shift 按键退出屏幕保护 |
| 打断屏幕省电 | `notify/power.rs`（Windows `SetThreadExecutionState` + `SendInput`） | 提醒触发时重置显示器/系统空闲计时；屏保运行或超过 20 秒无输入时再模拟输入唤醒显示器；与触发模式联动（any=有待审核任务时，new=有新增任务时） |

## 触发判断与状态持久化

| 模式 | 判断 | 灯带效果 |
|---|---|---|
| `any` | 每轮只要有任务就提醒 | 每轮 `TASK`（有任务灯效） |
| `new` | 新增 = 当前 ID 集合 − 已提醒集合，非空才提醒 | 提醒时 `NEW`（新任务灯效）；后续无新增但仍有任务时切 `TASK` |

`new` 模式把已提醒过的任务 ID 写入 `state_file`（JSON），重启后仍可比对。为避免页面瞬时只渲染部分任务时被误判为新增，已提醒集合**不自动裁剪**（删除该文件即重置基准）。

## 设置窗口

- Windows：`src/ui/win.rs` 用 Win32 原生控件（EDIT / BUTTON / COMBOBOX）实现，不经过浏览器，没有本地 HTTP 服务端口
- 串口/波特率为下拉框：串口列表读取注册表 `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM`（`RegEnumValueW`），波特率为内置常用档位；音频文件通过 `GetOpenFileNameW` 弹出系统文件选择对话框
- 图标：窗口标题栏/任务栏图标取自 exe 内嵌资源（`LoadIconW`/`LoadImageW`，资源 ID 1，由 `scripts/embed_icon.py` 用 `BeginUpdateResourceW` 注入 `assets/icon.ico`）；托盘图标来自 `assets/tray_idle.rgba` / `tray_alert.rgba`（32x32 RGBA，由 `scripts/gen_icon.py` 生成并在编译时 `include_bytes!` 嵌入）
- 入口：托盘菜单「打开设置」（后台线程创建窗口，已打开时激活到前台）或命令行 `review-guard.exe --settings`（主线程阻塞运行，关闭窗口即退出）
- 保存：读取各控件 → 字段校验 → 写回 `config.toml`；监控循环通过文件修改时间感知并热加载
- 预览灯效：优先复用运行中的串口线程发送 `CFG` + `TEST:<effect>[:new|task]`（带界面当前未保存参数）；独立 `--settings` 进程则按界面上的串口/灯带参数临时打开串口发送
- 主窗口只保留常用项（提示方式、审核页地址、浏览器下拉、自动启动、隐藏窗口、刷新间隔、触发模式）；URL 关键字 / CSS 选择器 / 任务 ID 属性 / 状态文件 / 调试端口收进「高级设置…」模态子窗口（`ReviewGuardAdvancedWnd`）
- 「启动后隐藏程序窗口」通过 `GetConsoleProcessList` 判断控制台是否为本进程独占（双击 exe 场景），再用 `ShowWindow(SW_HIDE)` 隐藏，不影响从 cmd / 批处理启动时的日志输出
- 其他平台（Linux）：`src/ui/term.rs` 提供终端交互式问答设置

## 跨平台

- **Windows x64**：单一 `.exe`（无额外 DLL/运行库文件），托盘 + 全部通道可用
- **Linux**：同一份代码编译；声音/通知/CDP/串口可用，`--settings` 为终端交互式设置；托盘图标与原生窗口暂未启用（见 docs/CONFIG.md）
- 串口设备名、浏览器路径、通知后端由配置或系统 API 自动适配
