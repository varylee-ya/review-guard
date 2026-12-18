# ESP32-C3 Mini + WS2812B 灯带固件（MicroPython）
#
# 功能：通过 USB CDC 串口接收 PC 端指令，用灯带颜色/灯效提示审核任务。
# 没有任务（或长时间收不到 PC 心跳）时灯带全黑。
#
# 通讯协议（换行结尾的纯文本）：
#   PC -> ESP32:
#     PING                                         -> 应答 OK:PONG
#     CFG:<count>:<speed>:<brightness>:<taskRGB>:<newRGB>
#                                                  灯珠数 / 帧间隔ms / 亮度0-100 / 两种颜色
#     NEW:<count>:<effect>                        有新任务
#     TASK:<count>:<effect>                       有任务待处理
#     TEST:<effect>[:new|task]                     预览灯效（4 秒后恢复原状态；可选颜色角色）
#     CLEAR / OFF                                 全黑
#   ESP32 -> PC:
#     READY / OK:<msg>
#
# 灯效（effect）：rainbow 彩虹流动 / rainbow_chase 彩虹跑马灯 / rainbow_comet 彩虹流星 /
#                 gradient 双色渐变流动 / confetti 随机彩纸 / random 随机彩色 /
#                 rainbow_solid 随机彩色常亮 / rainbow_sparkle 随机彩色星光闪烁 /
#                 rainbow_blink 随机彩色闪烁 /
#                 comet 流星拖尾 / breath 呼吸 / pulse 脉冲波浪 / chase 跑马灯 /
#                 blink 闪烁 / sparkle 星光闪烁 / solid 常亮 /
#                 stack 任务计数条 / off 熄灭
#
# 引脚、灯珠数等可在 config.py 覆盖。

import math
import sys
import time

try:
    import config
except ImportError:
    config = None

from machine import Pin
from neopixel import NeoPixel

# ---------- 默认参数（可被 config.py 覆盖） ----------
LED_PIN = getattr(config, "LED_PIN", 4)            # WS2812B 数据脚
LED_COUNT = getattr(config, "LED_COUNT", 60)       # 灯珠数量（1 米 60 颗）
SPEED_MS = getattr(config, "SPEED_MS", 60)         # 动画帧间隔（毫秒）
BRIGHTNESS = getattr(config, "BRIGHTNESS", 70)     # 亮度 0-100
BAUD = getattr(config, "BAUD", 115200)
COLOR_TASK = getattr(config, "COLOR_TASK", (255, 60, 60))
COLOR_NEW = getattr(config, "COLOR_NEW", (255, 160, 0))
EFFECT_TASK = getattr(config, "EFFECT_TASK", "breath")
EFFECT_NEW = getattr(config, "EFFECT_NEW", "rainbow")
LINK_TIMEOUT_MS = getattr(config, "LINK_TIMEOUT_MS", 60000)
TEST_MS = 4000

EFFECTS = ("rainbow", "rainbow_chase", "rainbow_comet", "gradient",
           "confetti", "random", "rainbow_solid", "rainbow_sparkle",
           "rainbow_blink", "comet", "breath", "pulse", "chase",
           "blink", "sparkle", "solid", "stack", "off")

# ---------- 硬件初始化 ----------
np = NeoPixel(Pin(LED_PIN), LED_COUNT)
led_count = LED_COUNT
speed_ms = SPEED_MS
brightness = BRIGHTNESS
color_task = COLOR_TASK
color_new = COLOR_NEW

# ---------- 运行状态 ----------
mode = "idle"          # idle(全黑) / task / new
effect = EFFECT_TASK   # 当前灯效名
value = 0              # 任务数 / 新增数
test_effect = None     # 预览中的灯效
test_role = "task"     # 预览使用哪一套颜色：new=新任务颜色 / task=有任务颜色
test_until = 0
last_input = time.ticks_ms()
frame_at = time.ticks_ms()
start_at = time.ticks_ms()
frame_no = 0
dirty = True           # 需要立即重绘（状态或参数变化）


def reply(msg):
    try:
        sys.stdout.write("OK:" + msg + "\n")
    except Exception:
        pass


def clamp(v, lo, hi):
    return lo if v < lo else (hi if v > hi else v)


def scale(color, f):
    """颜色按亮度系数缩放"""
    b = clamp(brightness, 0, 100) / 100.0
    k = f * b
    return (int(color[0] * k), int(color[1] * k), int(color[2] * k))


def hsv_to_rgb(h, s, v):
    """h: 0-360, s/v: 0-1"""
    h = h % 360
    c = v * s
    x = c * (1 - abs((h / 60.0) % 2 - 1))
    if h < 60:
        r, g, b = c, x, 0
    elif h < 120:
        r, g, b = x, c, 0
    elif h < 180:
        r, g, b = 0, c, x
    elif h < 240:
        r, g, b = 0, x, c
    elif h < 300:
        r, g, b = x, 0, c
    else:
        r, g, b = c, 0, x
    m = v - c
    return (int((r + m) * 255), int((g + m) * 255), int((b + m) * 255))


def parse_color(s, default):
    try:
        parts = s.split(",")
        if len(parts) != 3:
            return default
        return (clamp(int(parts[0]), 0, 255),
                clamp(int(parts[1]), 0, 255),
                clamp(int(parts[2]), 0, 255))
    except Exception:
        return default


def all_off():
    np.fill((0, 0, 0))
    np.write()


def set_led_count(c):
    """按 CFG 下发的灯珠数量重建 NeoPixel 缓冲（开机时按 config 的 LED_COUNT）"""
    global np, led_count
    new_np = NeoPixel(Pin(LED_PIN), c)
    new_np.fill((0, 0, 0))
    new_np.write()
    np = new_np
    led_count = c


# ---------- 指令处理 ----------
def handle_line(line):
    global mode, effect, value, led_count, speed_ms, brightness
    global color_task, color_new, test_effect, test_role, test_until, dirty, frame_no, start_at

    line = line.strip()
    if not line:
        return

    if line == "PING":
        reply("PONG")
        return
    if line == "CLEAR" or line == "OFF":
        mode = "idle"
        test_effect = None
        test_until = 0
        dirty = True
        all_off()
        reply(line)
        return
    if line.startswith("CFG:"):
        parts = line.split(":")
        # CFG:<count>:<speed>:<brightness>:<taskRGB>:<newRGB>
        try:
            if len(parts) > 1:
                c = int(parts[1])
                if 1 <= c <= 300 and c != led_count:
                    try:
                        set_led_count(c)
                    except Exception:
                        pass
            if len(parts) > 2:
                speed_ms = clamp(int(parts[2]), 10, 2000)
            if len(parts) > 3:
                brightness = clamp(int(parts[3]), 0, 100)
            if len(parts) > 4:
                color_task = parse_color(parts[4], color_task)
            if len(parts) > 5:
                color_new = parse_color(parts[5], color_new)
        except Exception:
            pass
        dirty = True
        reply("CFG")
        return
    if line.startswith("NEW:"):
        parts = line.split(":")
        try:
            value = int(parts[1])
        except Exception:
            value = 0
        effect = parts[2] if len(parts) > 2 and parts[2] in EFFECTS else EFFECT_NEW
        mode = "new"
        test_effect = None
        test_until = 0
        frame_no = 0
        start_at = time.ticks_ms()
        dirty = True
        reply("NEW")
        return
    if line.startswith("TASK:"):
        parts = line.split(":")
        try:
            value = int(parts[1])
        except Exception:
            value = 0
        effect = parts[2] if len(parts) > 2 and parts[2] in EFFECTS else EFFECT_TASK
        mode = "task"
        test_effect = None
        test_until = 0
        frame_no = 0
        start_at = time.ticks_ms()
        dirty = True
        reply("TASK")
        return
    if line.startswith("TEST:"):
        parts = line[5:].strip().split(":")
        eff = parts[0] if parts else ""
        role = parts[1] if len(parts) > 1 and parts[1] in ("new", "task") else "task"
        if eff in EFFECTS:
            test_effect = eff
            test_role = role
            test_until = time.ticks_add(time.ticks_ms(), TEST_MS)
            frame_no = 0
            start_at = time.ticks_ms()
            dirty = True
            reply("TEST")
        else:
            reply("UNKNOWN")
        return
    reply("UNKNOWN")


# ---------- 灯效渲染 ----------
def mix(c1, c2, k):
    """两色线性混合，k=0 取 c1，k=1 取 c2"""
    return (int(c1[0] + (c2[0] - c1[0]) * k),
            int(c1[1] + (c2[1] - c1[1]) * k),
            int(c1[2] + (c2[2] - c1[2]) * k))


def render(eff, t, frame_index, use_new=False):
    """渲染一帧。t=当前灯效已持续时间(ms)，frame_index=帧序号，use_new=使用新任务颜色"""
    n = led_count
    b = clamp(brightness, 0, 100) / 100.0
    step = max(speed_ms, 10)

    if eff == "off" or b <= 0:
        np.fill((0, 0, 0))
        return

    if eff == "solid":
        np.fill(scale(color_new if use_new else color_task, 1.0))
        return

    if eff == "rainbow_solid":
        # 随机彩色常亮：每颗灯固定一种随机颜色，整条常亮不闪
        for i in range(n):
            hue = (i * 137 + i * i * 29 + 53) % 360
            np[i] = hsv_to_rgb(hue, 1.0, b)
        return

    if eff == "rainbow_sparkle":
        # 随机彩色星光闪烁：随机位置亮点，每颗颜色随机、随时间变化
        np.fill((0, 0, 0))
        step_s = max(1, speed_ms * 2)
        k = t // step_s
        lit = clamp(n // 3, 1, n)
        for i in range(lit):
            idx = ((k * 7 + i * 5) ^ (k >> 1)) % n
            hue = (idx * 61 + k * 97) % 360
            f = 0.35 + 0.65 * (((k + i * 3) % 5) / 4.0)
            np[idx] = hsv_to_rgb(hue, 1.0, b * f)
        return

    if eff == "rainbow_blink":
        # 随机彩色闪烁：整条同步明灭，每次亮起换一组随机彩色
        k = t // max(speed_ms * 4, 20)
        if k % 2 == 0:
            for i in range(n):
                hue = (i * 137 + (k // 2) * 41 + 53) % 360
                np[i] = hsv_to_rgb(hue, 1.0, b)
        else:
            np.fill((0, 0, 0))
        return

    if eff == "blink":
        col = color_new if use_new else color_task
        on = (t // (speed_ms * 4)) % 2 == 0
        np.fill(scale(col, 1.0) if on else (0, 0, 0))
        return

    if eff == "breath":
        col = color_new if use_new else color_task
        # 三角波，周期 2.4s
        phase = t % 2400
        tri = phase / 1200.0 if phase < 1200 else (2400 - phase) / 1200.0
        f = 0.08 + 0.92 * tri
        np.fill(scale(col, f))
        return

    if eff == "chase":
        col = color_new if use_new else color_task
        np.fill((0, 0, 0))
        head = (t // max(speed_ms, 10)) % n
        np[head] = scale(col, 1.0)
        np[(head - 1) % n] = scale(col, 0.35)
        np[(head - 2) % n] = scale(col, 0.12)
        return

    if eff == "comet":
        col = color_new if use_new else color_task
        np.fill((0, 0, 0))
        head = (t // max(speed_ms, 10)) % n
        tail = max(3, n // 3)
        for i in range(tail):
            f = 1.0 - i / float(tail)
            np[(head - i) % n] = scale(col, f * f)
        return

    if eff == "rainbow":
        np.fill((0, 0, 0))
        shift = int(t // step * 12)
        for i in range(n):
            hue = (i * 360 / n + shift) % 360
            np[i] = hsv_to_rgb(hue, 1.0, b)
        return

    if eff == "rainbow_chase":
        np.fill((0, 0, 0))
        k = t // step
        head = k % n
        trail = max(3, min(n, n // 4 + 2))
        for i in range(trail):
            f = 1.0 - i / float(trail)
            hue = (k * 24 + i * 20) % 360
            np[(head - i) % n] = hsv_to_rgb(hue, 1.0, b * f * f)
        return

    if eff == "rainbow_comet":
        np.fill((0, 0, 0))
        k = t // step
        head = k % n
        tail = max(4, min(n, n // 2))
        for i in range(tail):
            f = 1.0 - i / float(tail)
            hue = (k * 11 - i * 14) % 360
            np[(head - i) % n] = hsv_to_rgb(hue, 1.0, b * f * f)
        return

    if eff == "gradient":
        # 双色渐变流动：两色各占约半条灯带，仅交界 1 颗混合，整体沿灯带循环流动；
        # 少灯珠（如 12 颗）下也能清晰看到两种颜色
        step_g = max(speed_ms * 3, 60)
        shift = (t // step_g) % n
        half = max(1, n // 2)
        for i in range(n):
            pos = (i - shift) % n
            if pos < half:
                np[i] = scale(color_task, 1.0)
            elif pos == half and n >= 3:
                np[i] = scale(mix(color_task, color_new, 0.5), 1.0)
            else:
                np[i] = scale(color_new, 1.0)
        return

    if eff == "confetti":
        np.fill((0, 0, 0))
        k = t // max(20, speed_ms * 3)
        lit = clamp(n // 3, 2, n)
        for i in range(lit):
            idx = (i * 37 + k * 17 + (k * k) % n) % n
            hue = (i * 61 + k * 113) % 360
            f = 0.4 + 0.6 * (((i + k) % 4) / 3.0)
            np[idx] = hsv_to_rgb(hue, 1.0, b * f)
        return

    if eff == "random":
        k = t // max(40, speed_ms * 4)
        for i in range(n):
            hue = (i * 47 + k * 83 + i * k * 13) % 360
            f = 0.35 + 0.65 * (((k * 7 + i * 3) % 5) / 4.0)
            np[i] = hsv_to_rgb(hue, 1.0, b * f)
        return

    if eff == "pulse":
        col = color_new if use_new else color_task
        np.fill((0, 0, 0))
        center = (n - 1) / 2.0
        tt = t / 300.0
        for i in range(n):
            d = abs(i - center)
            f = 0.5 + 0.5 * math.sin(tt - d * 0.9)
            np[i] = scale(col, f)
        return

    if eff == "sparkle":
        col = color_new if use_new else color_task
        np.fill((0, 0, 0))
        step = max(1, speed_ms * 2)
        k = t // step
        lit = clamp(n // 3, 1, n)
        for i in range(lit):
            idx = ((k * 7 + i * 5) ^ (k >> 1)) % n
            f = 0.35 + 0.65 * (((k + i * 3) % 5) / 4.0)
            np[idx] = scale(col, f)
        return

    if eff == "stack":
        col = color_new if use_new else color_task
        np.fill((0, 0, 0))
        lit = clamp(value, 1, n)
        for i in range(lit):
            np[i] = scale(col, 1.0)
        # 最后一颗闪烁提示
        if (t // 500) % 2 == 0:
            np[lit - 1] = scale(col, 0.45)
        return

    # 未知灯效：常亮兜底
    np.fill(scale(color_task, 0.8))


def tick():
    """主循环每次调用：读指令 + 渲染"""
    global last_input, frame_at, frame_no, dirty, test_effect, test_until, mode
    now = time.ticks_ms()

    line = read_line()
    if line:
        handle_line(line)
        last_input = now

    # 断链保护：超过 60 秒没收到 PC 任何消息则视为无提醒，全黑
    if mode != "idle" and time.ticks_diff(now, last_input) > LINK_TIMEOUT_MS:
        mode = "idle"
        test_effect = None
        dirty = True
        all_off()

    # 预览到期：恢复原状态
    if test_effect is not None and time.ticks_diff(now, test_until) >= 0:
        test_effect = None
        dirty = True

    # 空闲且无预览：保持全黑，不做动画
    if mode == "idle" and test_effect is None:
        if dirty:
            all_off()
            dirty = False
        return

    interval = max(10, speed_ms)
    if not dirty and time.ticks_diff(now, frame_at) < interval:
        return
    frame_at = now
    dirty = False

    if test_effect is not None:
        eff = test_effect
        t = time.ticks_diff(now, start_at)
        render(eff, t, frame_no, test_role == "new")
    else:
        t = time.ticks_diff(now, start_at)
        render(effect, t, frame_no, mode == "new")
    np.write()
    frame_no += 1


# ---------- 输入读取 ----------
_poll = None
try:
    import uselect
    _poll = uselect.poll()
    _poll.register(sys.stdin, uselect.POLLIN)
except Exception:
    _poll = None


def read_line():
    """非阻塞读取一行；没有完整行返回 None"""
    try:
        if _poll is not None:
            if not _poll.poll(0):
                return None
        line = sys.stdin.readline()
        if not line:
            return None
        return line
    except Exception:
        return None


# ---------- 主循环 ----------
def main():
    global last_input
    all_off()
    reply("READY")
    last_input = time.ticks_ms()
    while True:
        tick()
        time.sleep_ms(5)


main()
