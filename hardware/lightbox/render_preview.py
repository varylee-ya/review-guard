#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把 STL 渲染成预览图（纯 numpy + Pillow，正交投影 + 简单 Z-buffer）。"""
import math
import struct
import sys
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent


def load_stl(path):
    data = Path(path).read_bytes()
    n = struct.unpack_from("<I", data, 80)[0]
    arr = np.frombuffer(data, dtype=np.uint8, count=n * 50, offset=84).reshape(n, 50)
    tri = arr[:, 12:48].copy().view("<f4").reshape(n, 3, 3).astype(np.float64)
    return tri


def camera_basis(view_dir):
    """view_dir: 从场景指向相机的方向"""
    f = np.array(view_dir, dtype=float)
    f /= np.linalg.norm(f)
    # 上方向尽量为 +Z
    up = np.array([0.0, 0.0, 1.0])
    r = np.cross(up, f)
    r /= np.linalg.norm(r)
    u = np.cross(f, r)
    return r, u, f


def render(tris, size=(1800, 900), view_dir=(1.0, -0.9, 0.7), zoom=1.0, bg=(247, 248, 250), edge=True):
    Wpx, Hpx = size
    r, u, f = camera_basis(view_dir)
    P = tris.reshape(-1, 3)
    cx, cy, cz = P[:, 0], P[:, 1], P[:, 2]
    sx = P @ r
    sy = P @ u
    sz = P @ f  # 越大越靠近相机
    # 自适应缩放/居中
    minx, maxx = sx.min(), sx.max()
    miny, maxy = sy.min(), sy.max()
    scale = min((Wpx - 220) / (maxx - minx), (Hpx - 220) / (maxy - miny)) * zoom
    ox = (Wpx - scale * (maxx - minx)) / 2 - scale * minx
    oy = (Hpx - scale * (maxy - miny)) / 2 + scale * maxy
    px = sx * scale + ox
    py = -sy * scale + oy
    px = px.reshape(-1, 3)
    py = py.reshape(-1, 3)
    depth = sz.reshape(-1, 3)

    img = np.zeros((Hpx, Wpx, 3), dtype=np.float64)
    img[:] = bg
    zbuf = np.full((Hpx, Wpx), -1e18, dtype=np.float64)

    # 光照
    light = np.array([0.35, -0.55, 0.75])
    light /= np.linalg.norm(light)
    base = np.array([154.0, 183.0, 205.0])  # PETG 雾蓝灰

    tri_normals = np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
    ln = np.linalg.norm(tri_normals, axis=1)
    ln[ln == 0] = 1
    tri_normals = tri_normals / ln[:, None]

    for ti in range(len(tris)):
        x = px[ti]
        y = py[ti]
        z = depth[ti]
        x0, x1 = int(math.floor(x.min())), int(math.ceil(x.max()))
        y0, y1 = int(math.floor(y.min())), int(math.ceil(y.max()))
        if x1 < 0 or y1 < 0 or x0 >= Wpx or y0 >= Hpx:
            continue
        x0, x1 = max(x0, 0), min(x1, Wpx - 1)
        y0, y1 = max(y0, 0), min(y1, Hpx - 1)
        if x1 < x0 or y1 < y0:
            continue
        den = (y[1] - y[2]) * (x[0] - x[2]) + (x[2] - x[1]) * (y[0] - y[2])
        if abs(den) < 1e-9:
            continue
        xs = np.arange(x0, x1 + 1) + 0.5
        ys = np.arange(y0, y1 + 1) + 0.5
        gx, gy = np.meshgrid(xs, ys)
        w0 = ((y[1] - y[2]) * (gx - x[2]) + (x[2] - x[1]) * (gy - y[2])) / den
        w1 = ((y[2] - y[0]) * (gx - x[2]) + (x[0] - x[2]) * (gy - y[2])) / den
        w2 = 1 - w0 - w1
        mask = (w0 >= -1e-6) & (w1 >= -1e-6) & (w2 >= -1e-6)
        if not mask.any():
            continue
        zz = w0 * z[0] + w1 * z[1] + w2 * z[2]
        sub_z = zbuf[y0:y1 + 1, x0:x1 + 1]
        upd = mask & (zz > sub_z)
        if not upd.any():
            continue
        n = tri_normals[ti]
        # 双面光照（STL 法向可能朝向观察者）
        if n @ f < 0:
            n = -n
        shade = 0.35 + 0.65 * max(0.0, float(n @ light))
        color = np.clip(base * shade + 18 * shade, 0, 255)
        sub_img = img[y0:y1 + 1, x0:x1 + 1]
        sub_img[upd] = color
        sub_z[upd] = zz[upd]

    out = Image.fromarray(np.clip(img, 0, 255).astype(np.uint8), "RGB")

    if edge:
        # 深度/法向边缘轻微描边，增强轮廓
        z = zbuf.copy()
        dx = np.zeros_like(z)
        dy = np.zeros_like(z)
        dx[:, :-1] = np.abs(np.diff(z, axis=1))
        dy[:-1, :] = np.abs(np.diff(z, axis=0))
        ed = (dx > 0.8) | (dy > 0.8)
        arr = np.array(out)
        arr[ed] = (arr[ed].astype(np.float32) * 0.62).astype(np.uint8)
        out = Image.fromarray(arr, "RGB")
    return out


def make_preview():
    tris = load_stl(HERE / "review-guard-lightbox.stl")
    im1 = render(tris, (1800, 720), view_dir=(1.0, -0.75, 0.55), zoom=1.10)
    im2 = render(tris, (1800, 720), view_dir=(-1.0, 0.85, 0.55), zoom=1.10)
    canvas = Image.new("RGB", (1800, 1520), (247, 248, 250))
    canvas.paste(im1, (0, 20))
    canvas.paste(im2, (0, 770))
    d = ImageDraw.Draw(canvas)
    try:
        font = ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 30)
        small = ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 23)
    except Exception:
        font = ImageFont.load_default()
        small = font
    d.text((40, 24), "灯箱外壳 STL 预览  ·  206 × 14 × 10.4 mm  ·  PETG 免支撑平放打印", font=font, fill=(45, 65, 85))
    d.text((40, 664), "① 插入端（亚克力灯板从此端水平插槽推入；端面槽口 11.6 × 1.3）", font=small, fill=(72, 90, 108))
    d.text((40, 1414), "② 出线端（Ø5.6 圆孔；孔底与内腔底面齐平，5mm 线贴底穿出）", font=small, fill=(72, 90, 108))
    out = HERE / "preview_views.png"
    canvas.save(out)
    print("written:", out)

    # 尺寸示意图（可选）由 make_section() 生成
    try:
        make_section()
    except Exception as e:
        print("section skip:", e)


def make_section():
    """生成带标注的横截面尺寸图"""
    from generate_lightbox import (channel_profile, W, H, SIDE, BASE, GROOVE_BOT,
                                   GROOVE_H, GROOVE_D, SLOT_W, SLOT_TOP, INNER_W, WIRE_DIA,
                                   LIP_IN_L, LIP_IN_R, OPEN_TOP_W, LIP_OVERHANG, LIP_CHAMFER)
    scale = 34.0
    ox, oy = 360, 780  # 截面原点（y=0,z=0）在画布上的位置
    def map_pt(y, z):
        return (ox + y * scale, oy - z * scale)
    canvas = Image.new("RGB", (1800, 980), (247, 248, 250))
    d = ImageDraw.Draw(canvas)
    try:
        font = ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 28)
        small = ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 21)
        tiny = ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 18)
    except Exception:
        font = small = tiny = ImageFont.load_default()

    d.text((40, 24), "横截面结构与尺寸（单位 mm，未按比例标注可读性）", font=font, fill=(45, 65, 85))

    # 外壳截面
    poly = [map_pt(y, z) for y, z in channel_profile()]
    d.polygon(poly, fill=(154, 183, 205), outline=(70, 92, 110))

    # 亚克力灯板 11.2 × 1.0
    y0, y1 = W / 2 - 11.2 / 2, W / 2 + 11.2 / 2
    z0, z1 = GROOVE_BOT, GROOVE_BOT + 1.0
    d.rectangle([map_pt(y0, z1), map_pt(y1, z0)], fill=(150, 205, 235), outline=(30, 120, 170))
    d.text(map_pt(4.8, GROOVE_BOT + 0.15), "磨砂亚克力 1.0", font=tiny, fill=(15, 70, 105))

    # 灯带（8mm 宽 + LED 凸起）贴内腔底面
    sy0, sy1 = W / 2 - 4.0, W / 2 + 4.0
    d.rectangle([map_pt(sy0, BASE + 0.28), map_pt(sy1, BASE)], fill=(240, 170, 60), outline=(120, 80, 20))
    # 示意 LED
    for cnt in range(4):
        cy = sy0 + 1.6 + cnt * 1.6
        d.rectangle([map_pt(cy - 0.45, BASE + 1.1), map_pt(cy + 0.45, BASE + 0.28)], fill=(255, 235, 170), outline=(140, 100, 40))
    d.text(map_pt(1.0, BASE + 1.75), "8mm 灯带（背面双面胶贴底）", font=tiny, fill=(120, 70, 10))

    # 尺寸线辅助
    def dim_h(xa, xb, z, label, col=(65, 85, 105), tick=0.18, text_dy=-28):
        pa, pb = map_pt(xa, z), map_pt(xb, z)
        d.line([pa, pb], fill=col, width=2)
        for p in (pa, pb):
            d.line([(p[0], p[1] - 8), (p[0], p[1] + 8)], fill=col, width=2)
        tw = d.textlength(label, font=tiny)
        d.text(((pa[0] + pb[0]) / 2 - tw / 2, pa[1] + text_dy), label, font=tiny, fill=col)

    def dim_v(ya, za, zb, label, col=(65, 85, 105), text_dx=10):
        pa, pb = map_pt(ya, za), map_pt(ya, zb)
        d.line([pa, pb], fill=col, width=2)
        for p in (pa, pb):
            d.line([(p[0] - 8, p[1]), (p[0] + 8, p[1])], fill=col, width=2)
        d.text((pa[0] + text_dx, (pa[1] + pb[1]) / 2 - 12), label, font=tiny, fill=col)

    # 截面标注
    dim_h(0, W, -1.05, "14.0", text_dy=-6)
    dim_v(-1.05, 0, H, "10.4", text_dx=-84)
    dim_h(LIP_IN_L, LIP_IN_R, H + 0.85, f"透光窗 {OPEN_TOP_W:.1f}", text_dy=-30)
    dim_h(SIDE, W - SIDE, BASE - 0.0 + 0.02, "内宽 9.6", text_dy=26)
    dim_h(W / 2 - 5.8, W / 2 + 5.8, GROOVE_BOT + GROOVE_H + 0.02, "插槽总宽 11.6", text_dy=-32)
    dim_v(W + 0.85, GROOVE_BOT, GROOVE_BOT + GROOVE_H, "槽高 1.3", text_dx=10)
    dim_v(W + 0.85, BASE, GROOVE_BOT, "腔高 6.1", text_dx=10)
    d.text(map_pt(W + 2.9, SLOT_TOP + 0.28), "槽深 1.0（单侧）", font=tiny, fill=(65, 85, 105))
    d.text(map_pt(W + 1.5, BASE - 1.15), "底厚 1.8 / 侧壁 2.2", font=tiny, fill=(65, 85, 105))
    d.text(map_pt(-4.3, H + 2.35), "压边悬挑 0.7", font=tiny, fill=(65, 85, 105))
    d.text(map_pt(-4.3, H + 1.55), f"下内沿倒角 {LIP_CHAMFER:.1f}×45°", font=tiny, fill=(65, 85, 105))

    # 右侧说明
    tx = 1080
    lines = [
        ("盒子外形", "206.0 × 14.0 × 10.4 mm"),
        ("内腔", "201.2 × 9.6 × 6.1 mm"),
        ("灯带", "200 × 8 mm，背面胶粘在内腔底面"),
        ("亚克力灯板", "203.0 × 11.2 × 1.0 mm（磨砂）"),
        ("插槽", "底高 7.9；宽 11.6；高 1.3；两侧各深 1.0"),
        ("顶部压边", f"单侧悬挑 {LIP_OVERHANG:.1f}；下内沿 {LIP_CHAMFER:.1f}×45° 倒角；透光窗 {OPEN_TOP_W:.1f}"),
        ("出线孔", "Ø5.6 mm（适配 Ø5 线），中心 z=4.6"),
        ("打印", "PETG，底面朝下平放，无需支撑"),
    ]
    y = 110
    for k, v in lines:
        d.text((tx, y), k, font=small, fill=(45, 65, 85))
        d.text((tx, y + 30), v, font=tiny, fill=(90, 105, 120))
        y += 86
    d.text((tx, y + 4), "LED 顶面到灯板底约 3.0 mm 混光间隙", font=tiny, fill=(70, 100, 120))

    # LED 发光方向示意
    d.line([map_pt(7, BASE + 1.2), map_pt(7, GROOVE_BOT - 0.1)], fill=(235, 170, 50), width=3)
    canvas.save(HERE / "preview_section.png")
    print("written:", HERE / "preview_section.png")


if __name__ == "__main__":
    make_preview()
