# ESP32 固件烧录与协议

固件为 MicroPython 脚本：先给 ESP32-C3 烧录 MicroPython 运行时，再上传两个 Python 文件。

## 1. 给 ESP32-C3 烧录 MicroPython

### 准备

- Python 3
- 安装 esptool：`pip install esptool`

### 下载固件

从 MicroPython 官网下载 ESP32-C3 通用固件（`.bin`）：
`https://micropython.org/download/ESP32_GENERIC_C3/`

### 擦除并烧录

**Windows**（假设串口为 COM3）：

```bash
esptool.py --port COM3 erase_flash
esptool.py --port COM3 --baud 460800 write_flash 0x0 ESP32_GENERIC_C3-xxxx.bin
```

**Linux**（假设为 /dev/ttyACM0）：

```bash
esptool.py --port /dev/ttyACM0 erase_flash
esptool.py --port /dev/ttyACM0 --baud 460800 write_flash 0x0 ESP32_GENERIC_C3-xxxx.bin
```

烧录时若提示无法连接，按住板子上的 BOOT 键再试。

## 2. 上传脚本到开发板

以 ampy 为例：

```bash
pip install adafruit-ampy
ampy --port COM3 put esp32/main.py main.py
ampy --port COM3 put esp32/config.py config.py
```

或用 Thonny：连接设备后，把两个文件保存到设备根目录，文件名分别为 `main.py` 和 `config.py`。

开发板重启后会自动运行 `main.py`，灯带先全黑，串口输出 `OK:READY`。

## 3. 固件默认参数（esp32/config.py）

| 参数 | 默认 | 说明 |
|---|---|---|
| `LED_PIN` | 4 | WS2812B 数据脚（按实际接线修改） |
| `LED_COUNT` | 12 | 灯珠数量（默认 12，按实物可在 `config.py` 修改；PC 端 CFG 也可动态调整） |
| `SPEED_MS` | 60 | 动画帧间隔（毫秒） |
| `BRIGHTNESS` | 70 | 亮度 0-100 |
| `BAUD` | 115200 | 串口波特率 |
| `COLOR_TASK` / `COLOR_NEW` | 红 / 橙 | 两种颜色 |
| `EFFECT_TASK` / `EFFECT_NEW` | `breath` / `rainbow` | 默认灯效 |
| `LINK_TIMEOUT_MS` | 60000 | 超过此时长收不到 PC 任何指令则全黑 |

以上参数在 PC 连接后会通过 `CFG` / `TASK` / `NEW` 指令覆盖，**以 PC 端设置窗口为准**。

## 4. 串口协议

纯文本、换行结尾。

### PC → ESP32

| 指令 | 含义 |
|---|---|
| `PING` | 心跳，ESP32 应答 `OK:PONG`；PC 每 5 秒发一次 |
| `CFG:<count>:<speed>:<brightness>:<taskR,taskG,taskB>:<newR,newG,newB>` | 灯珠数 / 帧间隔 ms / 亮度 0-100 / 两种颜色 |
| `NEW:<count>:<effect>` | 有新任务，`count` 为新增数 |
| `TASK:<count>:<effect>` | 有任务待处理，`count` 为任务总数 |
| `TEST:<effect>[:new\|task]` | 设置窗口预览灯效（可选颜色角色，不写默认 task），4 秒后自动恢复原状态 |
| `CLEAR` | 任务清空 → 全黑 |
| `OFF` | 手动关闭 → 全黑 |

### ESP32 → PC

| 应答 | 含义 |
|---|---|
| `OK:READY` | 固件启动完成 |
| `OK:PONG` / `OK:TASK` / `OK:NEW` / `OK:CLEAR` / `OK:CFG` / `OK:TEST` | 各指令应答 |
| `OK:UNKNOWN` | 未知指令或未知灯效 |

## 5. 灯效清单（`<effect>`）

| 名称 | 说明 |
|---|---|
| `rainbow` | 彩虹流动：整条灯带色相随位置与时间流动 |
| `rainbow_chase` | 彩虹跑马灯：流动的多彩拖尾跑马 |
| `rainbow_comet` | 彩虹流星：长拖尾且色相沿尾渐变 |
| `gradient` | 双色渐变流动：两种颜色各占约半条灯带，交界处 1 颗过渡，整体沿灯带循环流动（少灯珠也清晰） |
| `confetti` | 随机彩纸：随机位置的彩色亮点闪烁 |
| `random` | 随机彩色：整条每颗随机颜色并周期变化 |
| `rainbow_solid` | 随机彩色常亮：每颗灯固定一种随机颜色，整条常亮 |
| `rainbow_sparkle` | 随机彩色星光闪烁：随机位置亮点，颜色随机且随时间变化 |
| `rainbow_blink` | 随机彩色闪烁：整条同步明灭，每次亮起换一组随机彩色 |
| `comet` | 流星拖尾：单点带渐隐拖尾循环 |
| `breath` | 呼吸：整条灯带亮度渐亮渐暗 |
| `pulse` | 脉冲波浪：从中心向两侧扩散的明暗波 |
| `chase` | 跑马灯：单点带两节短拖尾循环 |
| `blink` | 闪烁：整条灯带间歇亮灭 |
| `sparkle` | 星光闪烁：随机位置明暗闪烁 |
| `solid` | 常亮 |
| `stack` | 任务计数条：按任务数量点亮 `min(count, 灯珠数)` 颗，最后一颗闪烁 |
| `off` | 熄灭（全黑） |

未知灯效按默认灯效处理。**当前无任务时固件收到 `CLEAR` 立即全黑并停止动画。**

## 6. 验证固件（无需 PC 程序）

用串口监视器（115200）发送文本指令（每条以换行结尾）：

```
PING                  -> 返回 OK:PONG
CFG:12:60:70:255,0,0:255,160,0
TASK:3:breath         -> 红色呼吸
NEW:2:rainbow         -> 彩虹流动
TEST:comet            -> 预览流星 4 秒后恢复
TEST:breath:new       -> 用新任务颜色预览呼吸
TEST:random           -> 预览随机彩色
CLEAR                 -> 全黑
```

## 7. 与 PC 端联调

1. 在设置窗口勾选「ESP32 灯带」，填写串口（如 COM3）、灯珠数量 12，保存
2. 在「新任务灯效 / 有任务灯效」选择灯效，可点「预览」直接测试
3. 调试页点「后台加一条」触发新任务，观察灯带先播新任务灯效，随后切到有任务灯效；任务清空后变全黑
4. 串口断开后 PC 端后台线程按 `reconnect_interval_secs` 自动重连，重连后自动补发 `CFG` 与当前灯效
5. 关闭 PC 程序后约 60 秒（`LINK_TIMEOUT_MS`）灯带自动全黑

## 常见问题

**Q：neopixel 导入失败**
A：确认烧录的是 ESP32-C3 通用固件（含 neopixel 模块）。部分精简固件不含该模块，需换官方固件。

**Q：串口收不到指令**
A：确认 PC 端串口号正确、没有被其它程序（如串口监视器）占用。同一串口不能被两个程序同时打开。

**Q：灯带颜色错乱或不亮**
A：检查 220Ω 电阻是否串联、共地是否可靠、供电是否充足、数据脚 `LED_PIN` 是否与实际接线一致。
