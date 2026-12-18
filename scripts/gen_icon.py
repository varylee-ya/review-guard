#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 review-guard 程序图标（纯标准库，无需 Pillow）。

输出（都在 assets/ 下）：
  icon.ico            多尺寸应用图标（16/24/32/48/64/128/256）
  icon.png            512x512 预览图
  tray_idle.rgba      32x32 托盘空闲图标（原始 RGBA 字节）
  tray_alert.rgba     32x32 托盘告警图标（原始 RGBA 字节）

图标设计：蓝紫渐变圆角方块 + 白色铃铛 + 红橙渐变"!"提醒徽章。
用法：python scripts/gen_icon.py
"""
import os
import struct
import zlib
import math

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets")


def clamp01(v):
    return 0.0 if v < 0.0 else (1.0 if v > 1.0 else v)


def mix(a, b, t):
    t = clamp01(t)
    return (
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    )


def in_rrect(x, y, x0, y0, x1, y1, r):
    cx = (x0 + x1) * 0.5
    cy = (y0 + y1) * 0.5
    hw = (x1 - x0) * 0.5 - r
    hh = (y1 - y0) * 0.5 - r
    dx = max(abs(x - cx) - hw, 0.0)
    dy = max(abs(y - cy) - hh, 0.0)
    return dx * dx + dy * dy <= r * r


def bell_inside(x, y):
    """铃铛（含顶钮、钟身、底沿、铃舌），虚拟坐标 0..1024"""
    # 顶钮
    if (x - 512) ** 2 + (y - 240) ** 2 <= 42 * 42:
        return True
    # 圆顶
    if 280 <= y <= 452:
        dy = y - 452
        hw = math.sqrt(max(172 * 172 - dy * dy, 0.0))
        if abs(x - 512) <= hw:
            return True
    # 钟身外扩
    if 452 < y <= 640:
        t = (y - 452) / 188.0
        hw = 172 + 92 * (t ** 1.7)
        if abs(x - 512) <= hw:
            return True
    # 底沿
    if in_rrect(x, y, 240, 620, 784, 672, 26):
        return True
    # 铃舌
    if (x - 512) ** 2 + (y - 742) ** 2 <= 48 * 48:
        return True
    return False


def badge_inside(x, y):
    return (x - 716) ** 2 + (y - 300) ** 2 <= 112 * 112


def render(size, mode="app"):
    """渲染 size x size 的 RGBA（bytearray）。mode: app / tray_idle / tray_alert"""
    buf = bytearray(size * size * 4)
    alert_bg = mode == "tray_alert"
    show_badge = mode == "app"
    scale = 1024.0 / size
    for py in range(size):
        y = (py + 0.5) * scale
        row = py * size * 4
        for px in range(size):
            x = (px + 0.5) * scale
            # ---- 背景圆角方形 ----
            if not in_rrect(x, y, 40, 40, 984, 984, 230):
                continue
            t = ((x - 40) + (y - 40)) / 2048.0
            if alert_bg:
                col = mix((216, 38, 68), (255, 122, 61), t)
            else:
                col = mix((56, 96, 255), (124, 58, 237), t)
            # 左上高光
            hd = math.hypot(x - 330, y - 170)
            if hd < 560:
                h = (1 - hd / 560.0)
                h = 0.20 * h * h
                col = mix(col, (255, 255, 255), h)
            # 底部轻微压暗，增加体积感
            vd = (y - 700) / 284.0
            if vd > 0:
                col = mix(col, (10, 8, 40), 0.16 * clamp01(vd))

            a = 1.0
            # ---- 铃铛 ----
            if bell_inside(x, y):
                bt = clamp01((y - 280) / 500.0)
                col = mix((255, 255, 255), (228, 234, 255), bt)
                # 徽章的白色描边压住铃铛
                if show_badge and (x - 716) ** 2 + (y - 300) ** 2 <= 134 * 134:
                    col = (255, 255, 255)
            # ---- 通知徽章 ----
            if show_badge and badge_inside(x, y):
                bt = ((x - 604) + (y - 188)) / 448.0
                col = mix((255, 59, 92), (255, 122, 61), bt)
                # 白色感叹号
                if in_rrect(x, y, 700, 226, 732, 322, 16):
                    col = (255, 255, 255)
                if (x - 716) ** 2 + (y - 356) ** 2 <= 19 * 19:
                    col = (255, 255, 255)

            i = row + px * 4
            buf[i] = int(clamp01(col[0] / 255.0) * 255 + 0.5)
            buf[i + 1] = int(clamp01(col[1] / 255.0) * 255 + 0.5)
            buf[i + 2] = int(clamp01(col[2] / 255.0) * 255 + 0.5)
            buf[i + 3] = int(a * 255 + 0.5)
    return buf


def downsample(src, src_size, dst_size):
    buf = bytearray(dst_size * dst_size * 4)
    ratio = src_size // dst_size if src_size % dst_size == 0 else None
    for y in range(dst_size):
        for x in range(dst_size):
            if ratio:
                r = g = b = a = 0
                n = ratio * ratio
                for dy in range(ratio):
                    sy = y * ratio + dy
                    base = (sy * src_size + x * ratio) * 4
                    for dx in range(ratio):
                        i = base + dx * 4
                        r += src[i]
                        g += src[i + 1]
                        b += src[i + 2]
                        a += src[i + 3]
                o = (y * dst_size + x) * 4
                buf[o] = r // n
                buf[o + 1] = g // n
                buf[o + 2] = b // n
                buf[o + 3] = a // n
            else:
                # 双线性采样（非整数倍尺寸，如 48、24）
                sx = (x + 0.5) * src_size / dst_size - 0.5
                sy = (y + 0.5) * src_size / dst_size - 0.5
                x0 = int(math.floor(sx))
                y0 = int(math.floor(sy))
                fx = sx - x0
                fy = sy - y0
                vals = [0.0, 0.0, 0.0, 0.0]
                for dy in (0, 1):
                    for dx in (0, 1):
                        xx = min(max(x0 + dx, 0), src_size - 1)
                        yy = min(max(y0 + dy, 0), src_size - 1)
                        i = (yy * src_size + xx) * 4
                        w = (fx if dx else 1 - fx) * (fy if dy else 1 - fy)
                        vals[0] += src[i] * w
                        vals[1] += src[i + 1] * w
                        vals[2] += src[i + 2] * w
                        vals[3] += src[i + 3] * w
                o = (y * dst_size + x) * 4
                buf[o] = int(vals[0] + 0.5)
                buf[o + 1] = int(vals[1] + 0.5)
                buf[o + 2] = int(vals[2] + 0.5)
                buf[o + 3] = int(vals[3] + 0.5)
    return buf


def png_bytes(rgba, size):
    raw = b"".join(
        b"\x00" + bytes(rgba[y * size * 4:(y + 1) * size * 4]) for y in range(size)
    )

    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def bmp_dib(rgba, size):
    hdr = struct.pack(
        "<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, size * size * 4, 0, 0, 0, 0
    )
    rows = []
    for y in range(size - 1, -1, -1):
        base = y * size * 4
        row = bytearray()
        for x in range(size):
            i = base + x * 4
            row += bytes((rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]))
        rows.append(bytes(row))
    mask_row = ((size + 31) // 32) * 4
    return hdr + b"".join(rows) + bytes(mask_row * size)


def write_ico(path, images):
    """images: list of (size, data_bytes)"""
    count = len(images)
    header = struct.pack("<HHH", 0, 1, count)
    entries = b""
    offset = 6 + 16 * count
    for size, data in images:
        entries += struct.pack(
            "<BBBBHHII",
            0 if size >= 256 else size,
            0 if size >= 256 else size,
            0,
            0,
            1,
            32,
            len(data),
            offset,
        )
        offset += len(data)
    with open(path, "wb") as f:
        f.write(header + entries + b"".join(d for _, d in images))


def main():
    os.makedirs(OUT, exist_ok=True)
    print("rendering 1024 master ...")
    master = render(1024, "app")

    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    images = []
    for s in ico_sizes:
        small = downsample(master, 1024, s)
        if s >= 256:
            images.append((s, png_bytes(small, s)))
        else:
            images.append((s, bmp_dib(small, s)))
    write_ico(os.path.join(OUT, "icon.ico"), images)
    print("icon.ico written")

    p512 = downsample(master, 1024, 512)
    with open(os.path.join(OUT, "icon.png"), "wb") as f:
        f.write(png_bytes(p512, 512))
    print("icon.png written")

    for mode, name in (("tray_idle", "tray_idle.rgba"), ("tray_alert", "tray_alert.rgba")):
        m = render(128, mode)
        small = downsample(m, 128, 32)
        with open(os.path.join(OUT, name), "wb") as f:
            f.write(bytes(small))
        print(name, len(small), "bytes")


if __name__ == "__main__":
    main()
