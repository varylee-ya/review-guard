# 审核任务提醒系统（Review Guard）

一个开源的审核任务监测与多通道提醒工具：接管你**手动登录**的网页审核页面，定时刷新并读取任务，按可配置的触发规则，通过声音、桌面通知、系统托盘、ESP32 灯带等方式提醒你。PC 端为**单一可执行文件**，内置原生设置窗口，无需安装，不依赖浏览器。

## 为什么需要它

很多内部审核平台的登录机制复杂（验证码、二次验证、企业 SSO），程序自动登录既困难又不稳定。本项目的思路是：

> **登录交给人类，监测交给程序。**

你正常登录一次，程序通过浏览器的调试接口（CDP）接管这个已登录页面，之后只做三件事：定时刷新、读取任务、触发提醒。程序不碰账号密码，也不需要逆向登录接口。

## 功能特性

- **自动启动调试浏览器**：启动程序时若调试端口未开，会按设置自动以调试模式启动 Chrome 或 Edge（浏览器可选），并打开审核页地址；打开的第一个页面就作为任务页，无需手写 URL 关键字
- **自动识别任务列表**：默认无需填写 CSS 选择器 / 任务 ID 属性，程序自动识别页面中的待审核列表（优先 `data-task-id` / `data-id`，其次按重复列表、表格行、操作按钮等特征判断）；支持任务列表位于内嵌 iframe 的审核系统（如「待办事项」页），并且只刷新任务所在的内嵌页，不会刷新外层页面丢失已打开的标签页；识别不准时可在「高级设置」里手动指定
- **浏览器接管**：通过 CDP 连接你手动登录的标签页，复用登录态；停在登录页时自动暂停刷新，不打断你登录；页面不是审核页（未检测到任务列表）时也不刷新，切回审核页后自动恢复
- **定时刷新**：间隔可配置（秒级），刷新后等待页面加载完成（Page.loadEventFired）再读取
- **两种触发模式**：
  - `any`：每次检测到有任务就提醒
  - `new`：仅当出现新任务时提醒（增量，状态持久化，重启后不重复提醒旧任务）
- **多种提醒方式，设置窗口里多选勾选**：
  - 声音：自定义 wav/mp3 文件，留空使用内置提示音
  - 桌面系统通知：显示任务数量
  - 系统托盘：有任务时图标变红并显示待处理数量
  - ESP32 灯带：无提醒时全黑；18 种灯效可选（彩虹流动、彩虹跑马灯、彩虹流星、双色渐变流动、随机彩纸、随机彩色、随机彩色常亮、随机彩色星光闪烁、随机彩色闪烁、流星拖尾、呼吸、脉冲波浪、跑马灯、闪烁、星光闪烁、常亮、任务计数条、熄灭）
  - 打断屏幕保护：触发提醒时模拟输入，退出正在运行的屏幕保护
  - 打断屏幕省电：触发提醒时亮起屏幕（唤醒显示器并重置空闲休眠计时）
  - 以上屏幕相关动作仅在提醒触发时执行：`any` 模式为每次检测到有待审核任务，`new` 模式为出现新增待审核任务（Windows 锁屏界面无法被绕过）
- **内置设置窗口**：原生 Windows 设置窗口（不经过浏览器，无本地服务端口），保存后程序自动热加载配置；Linux 下为终端交互式设置
- **启动后可隐藏窗口**：设置里勾选「启动后隐藏程序窗口」后，双击 exe 只显示托盘图标，不再弹出黑色控制台窗口（命令行 `--once` / `--help` 仍显示输出便于排查）
- **开机自动启动**：设置里勾选「开机自动启动」后，登录 Windows 即自动运行本程序（写入当前用户启动项，无需管理员权限；取消勾选即移除）
- **配置热加载**：手动编辑 `config.toml` 保存后也会自动生效
- **单一 exe**：Windows x64 下无需额外 DLL / 运行库文件（Linux 可用同一份源码编译）

## 目录结构

```
.
├── src/                      # PC 端 Rust 源码
│   ├── main.rs               # 入口、命令行参数、监控主循环
│   ├── config.rs             # 配置定义、加载/保存、默认值
│   ├── browser.rs            # 自动以调试模式启动 Chrome / Edge
│   ├── cdp.rs                # 轻量 CDP 客户端（发现标签页/刷新/执行 JS）
│   ├── detector.rs           # 触发判断与状态持久化
│   ├── ui.rs                 # 设置界面入口（按平台分发）
│   ├── ui/win.rs             # Windows 原生设置窗口（Win32 控件）
│   ├── ui/term.rs            # Linux 终端交互式设置
│   └── notify/               # 提醒通道
│       ├── sound.rs          # 声音
│       ├── desktop.rs        # 桌面通知
│       ├── tray.rs           # 托盘图标与菜单
│       └── serial.rs         # ESP32 串口协议
├── esp32/
│   ├── main.py               # ESP32 MicroPython 固件（多灯效）
│   └── config.py             # 固件默认参数（引脚/12 灯珠等）
├── config/
│   └── config.example.toml   # 带注释的配置示例
├── debug/
│   └── mock-review-page.html # 调试用模拟审核页
├── scripts/
│   ├── start-chrome-windows.bat  # Windows 浏览器调试模式启动脚本
│   └── start-chrome-linux.sh     # Linux 浏览器调试模式启动脚本
├── docs/                     # 详细文档
│   ├── CONFIG.md             # 配置与设置窗口说明
│   ├── HARDWARE.md           # 硬件接线与 BOM
│   ├── FIRMWARE.md           # 固件烧录与协议
│   └── ARCHITECTURE.md       # 架构与协议
└── README.md
```

## 快速开始

### 1. 运行程序

把 `review-guard.exe` 放到任意英文路径目录，双击运行。首次运行会在同目录自动生成 `config.toml`，并在 Windows 托盘显示图标。右键托盘图标可选择「打开设置」或「退出」。

也可以用命令行：

```bash
review-guard.exe                 # 后台监测（托盘菜单可打开设置）
review-guard.exe --settings      # 打开设置窗口（原生窗口）
review-guard.exe --once          # 刷新一次目标页面并打印读取到的任务（调试用）
review-guard.exe --mock-server   # 启动本地调试用审核测试服务（默认端口 8765）
review-guard.exe --config path\to\config.toml
```

### 2. 填写审核页地址（只需这一步）

双击 `review-guard.exe`，在托盘图标右键「打开设置」（或命令行运行 `review-guard.exe --settings`）：

1. 在「审核页地址」填写审核任务页的完整 URL（测试时可填 `http://127.0.0.1:8765/debug/mock-review-page.html`，需先启动本地审核测试服务，见下）；
2. 「浏览器」下拉选择想用的浏览器：`自动选择（推荐）` / `Google Chrome` / `Microsoft Edge`；
3. 保持勾选「启动程序时自动打开调试浏览器并进入审核页」；
4. 点击「保存设置」。

之后直接运行 `review-guard.exe`（或让它保持托盘运行）即可：程序发现 9222 端口未开时，会自动以调试模式启动所选浏览器、打开审核页。你只需要在打开的浏览器里**手动登录一次**，之后保持审核页标签打开。程序检测到页面停在登录界面时会暂停刷新，等你登录进入审核页后自动开始监测。

- 若「审核页地址」留空，程序也会自动打开浏览器；你在浏览器里手动进入审核页并保持它为第一个标签页即可（打开的第一个页面就作为任务页）。
- 登录态保存在配置文件同目录的 `chrome-profile` 文件夹里，下次启动仍保持登录。
- 调试端口已由其他方式开启时（例如手动运行了启动脚本），程序不会重复启动浏览器，会直接接管已有标签页。

> **首次试用（本地审核测试服务）**：`review-guard.exe --mock-server` 可在 `http://127.0.0.1:8765` 启动本地测试服务（任务每 30~60 秒自动新增，也可点页面「后台加一条」立即新增，刷新后可见）。也可以直接双击 `dist/start-chrome-windows.bat`：它会启动测试服务并用调试浏览器打开模拟审核页（该脚本保留用于测试和为其他工具手动开启调试端口，日常使用不再需要）。
> **Linux**：`bash scripts/start-chrome-linux.sh`，或同样在设置里启用自动启动（自动查找系统里的 Chrome / Chromium / Edge）。

### 3. 在设置窗口中配置提醒方式

点托盘菜单「打开设置」（或运行 `review-guard.exe --settings`），程序会直接弹出原生设置窗口（不经过浏览器，也没有本地网页服务）：

> 提示：设置窗口已打开时，再次点托盘「打开设置」会把已有窗口激活到前台；`--settings` 单独打开时，关闭窗口后程序即退出（正在托盘运行的监测进程不受影响）。Linux 下 `--settings` 为终端交互式问答设置。

- **提示方式（可多选）**：声音提示 / 桌面系统通知 / 托盘图标高亮 / ESP32 灯带 / 打断屏幕保护 / 打断屏幕省电（亮起屏幕）
- **浏览器与监测**：审核页地址、浏览器下拉、启动程序时自动打开调试浏览器、启动后隐藏程序窗口（只保留托盘图标）
- **提醒规则**：有任务就提醒 / 有新增任务才提醒；刷新间隔；新任务灯熄灭时间（秒，默认 10，0 表示不自动熄灭，仅作用于「有新增任务才提醒」模式的新任务灯效）
- **任务识别**：默认自动识别页面上的任务列表，一般无需设置；点「高级设置…」可手动指定 CSS 选择器 / 任务 ID 属性 / URL 关键字 / 状态文件 / 调试端口（普通用户保持默认即可）
- **ESP32 灯带**：灯珠数量（默认 12）、新任务灯效、有任务灯效、节奏、亮度（0~100，数字框与右侧渐变条双向同步，点击/拖动标尺调节）与两种颜色（各自左侧 RGB 输入框，右侧为色相条与饱和度条：点击或拖动条上标尺即可调色并写回 RGB 输入框，修改 RGB 文本时两条的标尺同步移动）；**串口**与**波特率**均为下拉选择（串口自动枚举本机 COM 口，插拔设备后重新打开窗口即可刷新），并可点「预览」立即在灯带上试灯效
- **声音与通知**：音频文件（点右侧「选择…」直接浏览 wav / mp3；留空用内置提示音）、音量、「测试声音」按钮（按当前未保存的文件和音量立即试听，失败会弹窗提示原因）、通知标题

点击「保存设置」并确认后，配置写回 `config.toml`，运行中的程序自动重新加载。

### 4. 验证

用测试服务验证：先运行 `review-guard.exe --mock-server`（或双击 `dist/start-chrome-windows.bat`），在设置窗口把「审核页地址」填为 `http://127.0.0.1:8765/debug/mock-review-page.html` 并保存；之后运行 `review-guard.exe` 会自动打开调试浏览器和模拟审核页并识别出任务。在页面上点「后台加一条」或等待后台自动新增 → 当前页面不变（提示“后台待刷新 N 条”）→ 等一个刷新周期，程序刷新页面后新任务出现并触发提醒（声音/通知/托盘/灯带）。测试服务运行期间任务保存在服务内存里，不会因程序反复刷新页面而丢失或倒计时重置。

> 需要查看程序运行日志时，可在设置里取消勾选「启动后隐藏程序窗口」并重启，或使用命令行 `review-guard.exe --once`（读取一次并打印）和 `review-guard.exe --help`。

## 从源码编译

需要 Rust 1.70+。

```bash
cargo build --release
```

产物在 `target/release/review-guard.exe`（Windows）或 `target/release/review-guard`（Linux），为单一可执行文件。

### Linux / 统信 UOS ARM64 静态版

统信 UOS 桌面版（飞腾 / 鲲鹏，均为 aarch64）离线部署使用 `dist-uos-arm64/` 目录或 `dist/review-guard-uos-arm64.tar.gz`：

- 编译目标 `aarch64-unknown-linux-musl`（musl 全静态链接，不依赖 glibc 版本，无需安装任何运行库）
- 为静态构建做的裁剪：Linux 不启用托盘（去掉 GTK3/libappindicator）；声音改为调用系统的 `paplay / pw-play / aplay / ffplay / mpv / play`（不链接 ALSA）；串口关闭 `serialport` 的 libudev 特性；设置窗口仅终端向导（`--settings`），其余功能（自动启动浏览器、任务识别、桌面通知、串口灯带、打断屏保/省电）保留
- 浏览器自动查找增加统信浏览器 / 深度浏览器（`uos-browser`、`org.deepin.browser`、`deepin-browser` 等）及 `/opt/apps/*/files/*browser*`，也可在 `[browser] browser` 直接填绝对路径
- 构建（需 `rustup target add aarch64-unknown-linux-musl`，并用 rust-lld 作为链接器）：

```bash
cargo rustc --release --target aarch64-unknown-linux-musl -- -C link-self-contained=yes
```

部署步骤见 `dist-uos-arm64/使用说明.txt`。

**图标资源**：程序图标定义在 `assets/icon.ico`（由 `python scripts/gen_icon.py` 生成，含 16~256 多尺寸，同时生成托盘图标数据 `assets/tray_*.rgba`）。Windows 下编译完成后运行一次：

```bash
python scripts/embed_icon.py dist/review-guard.exe
```

把图标注入 exe 资源（资源 ID 1），资源管理器/任务栏与设置窗口标题栏即显示该图标；未注入时程序仍可正常运行，只是显示系统默认图标。Linux 版忽略此步。

> **Windows 注意**：请把项目放在纯英文路径下（如 `D:\review-guard`）。GNU 工具链遇到含中文的路径会无法写出输出文件。推荐使用 MSVC 工具链（安装 Visual Studio Build Tools 后 `rustup default stable-x86_64-pc-windows-msvc`，再执行 `cargo build --release`）。

> **无 MSVC 的替代方案（本仓库 exe 即由此方式产出）**：使用 rustup 的 `gnullvm` 目标 + 自带 `rust-lld` 链接，不需要额外安装 mingw 或 Visual Studio：
>
> ```bash
> rustup component add rust-std-x86_64-pc-windows-gnullvm --toolchain stable-x86_64-pc-windows-gnu
> rustup component add rust-mingw-x86_64-pc-windows-gnullvm --toolchain stable-x86_64-pc-windows-gnu
> # 路径按本机 rustup 目录调整
> RL="$HOME/.rustup/toolchains/stable-x86_64-pc-windows-gnu/lib/rustlib"
> export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER="$RL/x86_64-pc-windows-gnu/bin/rust-lld.exe"
> SC="$RL/x86_64-pc-windows-gnullvm/lib/self-contained"
> SCG="$RL/x86_64-pc-windows-gnu/lib/self-contained"   # 补充 bcrypt/advapi32 等导入库
> cargo +stable-x86_64-pc-windows-gnu rustc --release --target x86_64-pc-windows-gnullvm -- \
>   -C "link-arg=$SC/crt2.o" -L "native=$SC" -L "native=$SCG"
> ```
>
> 产物位于 `target/x86_64-pc-windows-gnullvm/release/review-guard.exe`（本仓库的 `dist/review-guard.exe` 即由此方式构建）。

> **首次编译较慢**：依赖树较大（tokio / rodio / winit / serialport 等），首次编译需数分钟，属正常现象。

## 硬件（可选）

灯带提醒需要 ESP32-C3 Mini + WS2812B 灯带（1 米 60 颗规格，截取 20 厘米 = 12 颗）。详见 [docs/HARDWARE.md](docs/HARDWARE.md) 与 [docs/FIRMWARE.md](docs/FIRMWARE.md)。不接硬件时，在设置窗口取消勾选「ESP32 灯带」即可只用声音/通知/托盘。外壳 STL 与参数化建模脚本见 [hardware/c3-box](hardware/c3-box)（ESP32-C3 小盒）与 [hardware/lightbox](hardware/lightbox)（灯箱）。

## 开源协议

MIT License。详见 [LICENSE](LICENSE)。

## 免责声明

本项目仅用于个人工作效率工具，请在遵守你所在平台的使用条款与数据合规要求的前提下使用。程序只读取页面上你本人可见的任务信息，不做自动审核操作。
