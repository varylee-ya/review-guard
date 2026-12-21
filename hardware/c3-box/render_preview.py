#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把 ESP32-C3 小盒 STL 渲染成预览图（纯 numpy + Pillow，正交投影 + Z-buffer）。"""
import math
import struct
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
import generate_c3_box as G


def load_stl(path):
    data = Path(path).read_bytes()
    n = struct.unpack_from("<I", data, 80)[0]
    arr = np.frombuffer(data, dtype=np.uint8, count=n * 50, offset=84).reshape(n, 50)
    return arr[:, 12:48].copy().view("<f4").reshape(n, 3, 3).astype(np.float64)


def camera_basis(view_dir, up=(0.0, 0.0, 1.0)):
    f = np.array(view_dir, dtype=float)
    f /= np.linalg.norm(f)
    up = np.array(up, dtype=float)
    r = np.cross(up, f)
    if np.linalg.norm(r) < 1e-6:
        r = np.array([1.0, 0.0, 0.0])
    r /= np.linalg.norm(r)
    u = np.cross(f, r)
    return r, u, f


def render(tris, size=(800, 620), view_dir=(1.0, 1.1, 0.8), zoom=1.0, bg=(247, 248, 250),
           edge=True, up=(0.0, 0.0, 1.0), base_color=(154.0, 183.0, 205.0), margin=(120, 90)):
    Wpx, Hpx = size
    r, u, f = camera_basis(view_dir, up)
    P = tris.reshape(-1, 3)
    sx = P @ r
    sy = P @ u
    sz = P @ f
    minx, maxx = sx.min(), sx.max()
    miny, maxy = sy.min(), sy.max()
    scale = min((Wpx - margin[0]) / (maxx - minx), (Hpx - margin[1]) / (maxy - miny)) * zoom
    ox = (Wpx - scale * (maxx - minx)) / 2 - scale * minx
    oy = (Hpx - scale * (maxy - miny)) / 2 + scale * maxy
    px = (sx * scale + ox).reshape(-1, 3)
    py = (-sy * scale + oy).reshape(-1, 3)
    depth = sz.reshape(-1, 3)

    img = np.zeros((Hpx, Wpx, 3), dtype=np.float64)
    img[:] = bg
    zbuf = np.full((Hpx, Wpx), -1e18, dtype=np.float64)

    light = np.array([0.35, -0.55, 0.75])
    light /= np.linalg.norm(light)
    base = np.array(base_color, dtype=np.float64)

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
        if n @ f < 0:
            n = -n
        shade = 0.35 + 0.65 * max(0.0, float(n @ light))
        color = np.clip(base * shade + 18 * shade, 0, 255)
        sub_img = img[y0:y1 + 1, x0:x1 + 1]
        sub_img[upd] = color
        sub_z[upd] = zz[upd]

    out = Image.fromarray(np.clip(img, 0, 255).astype(np.uint8), "RGB")
    if edge:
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


def font(size):
    try:
        return ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", size)
    except Exception:
        return ImageFont.load_default()


def make_preview():
    base = load_stl(HERE / "review-guard-c3-base.stl")
    lid_asm = load_stl(HERE / "review-guard-c3-assembled.stl")
    # assembled.stl = base + lid，拆出 lid（装配态）
    lid_asm = lid_asm[len(base):]
    exploded = np.concatenate([base, lid_asm + np.array([0.0, 0.0, 9.0])])

    W, H = 860, 640
    canvas = Image.new("RGB", (W * 2, H * 2 + 70), (247, 248, 250))
    d = ImageDraw.Draw(canvas)
    d.text((34, 16), "ESP32-C3 SuperMini 小盒 · 底座 + 卡口上盖  ·  PETG 打印  ·  单位 mm", font=font(28), fill=(45, 65, 85))

    # 左上：总装（USB 端 + 出线侧）
    asm = np.concatenate([base, lid_asm])
    im = render(asm, (W, H), view_dir=(1.0, 1.15, 0.8), zoom=1.15)
    canvas.paste(im, (0, 62 + H * 0))
    d.text((28, 80), "① 总装（+Y 为 USB-C 开口，+X 为 Ø5.4 出线孔）", font=font(22), fill=(72, 90, 108))

    # 右上：底座（无盖）俯视斜看
    im2 = render(base, (W, H), view_dir=(0.85, 1.0, 1.25), zoom=1.16)
    canvas.paste(im2, (W, 62))
    d.text((W + 28, 80), "② 底座：内腔、中央支撑台、两侧卡台、USB-C 开口", font=font(22), fill=(72, 90, 108))

    # 左下：上盖底面（看定位圈、卡臂卡钩、压紧块）
    im3 = render(lid_asm, (W, H), view_dir=(0.8, 1.0, -0.85), zoom=1.15,
                 up=(0.0, 0.0, -1.0), margin=(130, 140))
    canvas.paste(im3, (0, 62 + H))
    d.text((28, 62 + H + 18), "③ 上盖底面：内定位圈 + 两根卡臂（端部卡钩）+ 两处板顶压紧块", font=font(22), fill=(72, 90, 108))

    # 右下：爆炸图
    im4 = render(exploded, (W, H), view_dir=(1.0, 1.15, 0.8), zoom=1.0, margin=(140, 170))
    canvas.paste(im4, (W, 62 + H))
    d.text((W + 28, 62 + H + 18), "④ 爆炸图：上盖下压，卡臂滑过 45° 卡台后回弹扣紧", font=font(22), fill=(72, 90, 108))

    out = HERE / "preview_views.png"
    canvas.save(out)
    print("written:", out)


def make_dims():
    """三视图尺寸示意图（俯视 / USB 端正视 / 出线侧侧视）"""
    S = 20.0
    canvas = Image.new("RGB", (1700, 1080), (247, 248, 250))
    d = ImageDraw.Draw(canvas)
    f_title, f_mid, f_tiny = font(30), font(23), font(17)
    col_line = (55, 75, 95)
    col_dim = (60, 90, 115)
    col_board = (215, 140, 45)
    col_usb = (40, 120, 180)

    def dim_h(x0, x1, y, label, dy=-24, col=col_dim):
        d.line([(x0, y), (x1, y)], fill=col, width=2)
        for xx in (x0, x1):
            d.line([(xx, y - 6), (xx, y + 6)], fill=col, width=2)
        tw = d.textlength(label, font=f_tiny)
        d.text(((x0 + x1) / 2 - tw / 2, y + dy), label, font=f_tiny, fill=col)

    def dim_v(y0, y1, x, label, dx=6, col=col_dim):
        d.line([(x, y0), (x, y1)], fill=col, width=2)
        for yy in (y0, y1):
            d.line([(x - 6, yy), (x + 6, yy)], fill=col, width=2)
        if label:
            d.text((x + dx, (y0 + y1) / 2 - 10), label, font=f_tiny, fill=col)

    def dashed_line(a, b, col, dash=7, gap=5, width=2):
        L = math.hypot(b[0] - a[0], b[1] - a[1])
        if L < 1:
            return
        n = max(1, int(L // (dash + gap)))
        for k in range(n + 1):
            t0 = k * (dash + gap) / L
            t1 = min(1.0, (k * (dash + gap) + dash) / L)
            if t0 >= 1:
                break
            d.line([(a[0] + (b[0] - a[0]) * t0, a[1] + (b[1] - a[1]) * t0),
                    (a[0] + (b[0] - a[0]) * t1, a[1] + (b[1] - a[1]) * t1)],
                   fill=col, width=width)

    def dashed_rect(pts, col, dash=7, gap=5):
        for k in range(4):
            dashed_line(pts[k], pts[(k + 1) % 4], col, dash, gap)

    d.text((36, 18), "ESP32-C3 SuperMini 小盒 · 三视图尺寸（单位 mm）", font=f_title, fill=(45, 65, 85))

    # ================= 俯视图（USB 朝上） =================
    ox, oy = 340, 680
    def P(x, y):
        return (ox + x * S, oy - y * S)

    def rectP(x0, y0, x1, y1, **kw):
        a = P(min(x0, x1), max(y0, y1))
        b = P(max(x0, x1), min(y0, y1))
        d.rectangle([a[0], a[1], b[0], b[1]], **kw)

    d.text((40, 86), "俯视图（上为 USB 端 +Y，右为出线侧 +X）", font=f_mid, fill=(45, 65, 85))
    rectP(-G.OX / 2, 0, G.OX / 2, G.OY, fill=(222, 231, 238), outline=col_line, width=3)
    rectP(-G.IX / 2, G.T, G.IX / 2, G.T + G.IY, fill=(250, 252, 253), outline=(120, 140, 155), width=2)
    rectP(-G.PED_W / 2, G.BOARD_YC - G.PED_L / 2, G.PED_W / 2, G.BOARD_YC + G.PED_L / 2,
          outline=(150, 170, 185), width=2)
    rectP(-G.BW / 2, G.BOARD_Y0, G.BW / 2, G.BOARD_Y1, fill=(246, 224, 190), outline=col_board, width=2)
    rectP(-4.47, G.BOARD_Y1, 4.47, G.BOARD_Y1 + G.USB_PROTRUDE,
          fill=(190, 220, 240), outline=col_usb, width=2)
    rectP(-3.2, G.BOARD_Y0 + 0.3, 3.2, G.BOARD_Y0 + 1.2, fill=(220, 90, 80), outline=(160, 50, 40))
    d.text(P(-3.0, G.BOARD_Y0 + 2.15), "陶瓷天线", font=f_tiny, fill=(150, 55, 45))
    rectP(-G.USB_OPEN_W / 2, G.OY - G.T, G.USB_OPEN_W / 2, G.OY,
          fill=(205, 228, 243), outline=col_usb, width=2)
    rectP(G.IX / 2, G.CABLE_Y - G.CABLE_R, G.OX / 2, G.CABLE_Y + G.CABLE_R,
          fill=(180, 210, 230), outline=col_usb, width=2)
    for s2 in (1, -1):
        xa, xb = sorted((s2 * G.WO, s2 * (G.WO + G.CATCH_P)))
        rectP(xa, G.CATCH_Y - G.CATCH_W / 2, xb, G.CATCH_Y + G.CATCH_W / 2,
              fill=(120, 160, 195), outline=col_line)
        xa, xb = sorted((s2 * G.AI, s2 * G.AO))
        rectP(xa, G.CATCH_Y - G.ARM_W / 2, xb, G.CATCH_Y + G.ARM_W / 2,
              outline=(40, 90, 130), width=2)
    # 上盖与压紧块虚线框
    dashed_rect([P(-G.LID_W / 2, (G.OY + G.LID_L) / 2), P(G.LID_W / 2, (G.OY + G.LID_L) / 2),
                 P(G.LID_W / 2, (G.OY - G.LID_L) / 2), P(-G.LID_W / 2, (G.OY - G.LID_L) / 2)],
                (50, 100, 145))
    for s2 in (1, -1):
        dashed_rect([P(s2 * G.PAD_X - G.PAD_W / 2, G.PAD_Y + G.PAD_L / 2),
                     P(s2 * G.PAD_X + G.PAD_W / 2, G.PAD_Y + G.PAD_L / 2),
                     P(s2 * G.PAD_X + G.PAD_W / 2, G.PAD_Y - G.PAD_L / 2),
                     P(s2 * G.PAD_X - G.PAD_W / 2, G.PAD_Y - G.PAD_L / 2)],
                    (200, 110, 40), dash=4, gap=3)
    # 板内文字
    d.text((170, 208), "USB-C 开口 9.12×3.44", font=f_tiny, fill=(30, 95, 140))
    d.text((398, 218), "Ø5.4 出线孔", font=f_tiny, fill=(30, 95, 140))
    d.text((ox - 86, 380), "ESP32-C3 SuperMini", font=f_tiny, fill=(170, 100, 30))
    d.text((ox - 48, 404), "18.1 × 22.5", font=f_tiny, fill=(170, 100, 30))
    d.text((ox - 44, 520), "中央支撑台 12×12", font=f_tiny, fill=(120, 145, 165))
    d.text((ox - 140, 654), "上盖压紧块（2 处）", font=f_tiny, fill=(190, 100, 35))

    dim_h(P(-G.OX / 2, 0)[0], P(G.OX / 2, 0)[0], 716, "21.8（底座外宽）")
    dim_h(P(-G.LID_W / 2, 0)[0], P(G.LID_W / 2, 0)[0], 752, "25.8（上盖外宽）", col=(45, 95, 140))
    xr = P(G.LID_W / 2 + 1.1, 0)[0]
    dim_v(P(0, 0)[1], P(0, G.OY)[1], xr, "26.0", dx=6)
    xr2 = P(G.LID_W / 2 + 2.9, 0)[0]
    dim_v(P(0, G.T)[1], P(0, G.T + G.IY)[1], xr2, "")
    d.text((xr2 + 6, 520), "内腔 22.8", font=f_tiny, fill=col_dim)
    d.text((40, 800), "橙框：电路板；虚线蓝框：上盖；橙虚线：板顶压紧块；蓝灰凸块：两侧卡台（外侧为卡臂）；", font=f_tiny, fill=(90, 105, 120))
    d.text((40, 826), "板上焊线从 +X 侧壁 Ø5.4 孔穿出，线缆贴板顶（z=4.2）上方通过，内腔净高 9.4。", font=f_tiny, fill=(90, 105, 120))

    # ================= 正视图（USB 端 +Y 壁） =================
    fx, fz = 1070, 420
    def F(x, z):
        return (fx + x * S, fz - z * S)

    def rectF(x0, z0, x1, z1, **kw):
        a = F(min(x0, x1), max(z0, z1))
        b = F(max(x0, x1), min(z0, z1))
        d.rectangle([a[0], a[1], b[0], b[1]], **kw)

    d.text((830, 48), "正视图（USB 端 +Y 壁）", font=f_mid, fill=(45, 65, 85))
    d.text((852, 142), "盖板 25.8 × 27.0 × 1.4", font=f_tiny, fill=(50, 90, 125))
    rectF(-G.OX / 2, 0, G.OX / 2, G.H0, fill=(222, 231, 238), outline=col_line, width=3)
    rectF(-G.LID_W / 2, G.H0, G.LID_W / 2, G.H0 + G.LID_T, fill=(206, 220, 232), outline=(50, 100, 145), width=2)
    rectF(-G.BW / 2, G.PCB_Z0, G.BW / 2, G.PCB_TOP, fill=(246, 224, 190), outline=col_board, width=2)
    rectF(-4.47, G.PCB_TOP, 4.47, G.PCB_TOP + 3.26, outline=col_usb, width=2)
    a = F(-G.USB_OPEN_W / 2, G.USB_ZC + G.USB_OPEN_H / 2)
    b = F(G.USB_OPEN_W / 2, G.USB_ZC - G.USB_OPEN_H / 2)
    d.rounded_rectangle([a[0], a[1], b[0], b[1]], radius=G.USB_OPEN_R * S,
                        outline=(30, 95, 140), width=3, fill=(205, 228, 243))
    # 内腔边界虚线
    for xd in (-G.IX / 2, G.IX / 2):
        dashed_line(F(xd, G.FLOOR), F(xd, G.H0), (140, 160, 175), dash=6, gap=4, width=1)

    dim_h(F(-G.OX / 2, 0)[0], F(G.OX / 2, 0)[0], F(0, -1.5)[1], "21.8")
    dim_v(F(0, 0)[1], F(0, G.H0 + G.LID_T)[1], F(G.LID_W / 2 + 1.2, 0)[0], "总高 12.4", dx=6)
    dim_h(F(-G.USB_OPEN_W / 2, 0)[0], F(G.USB_OPEN_W / 2, 0)[0],
          F(0, G.USB_ZC + G.USB_OPEN_H / 2 + 1.35)[1], "开口宽 9.12", dy=-23, col=(35, 95, 140))
    dim_v(F(0, G.USB_ZC - G.USB_OPEN_H / 2)[1], F(0, G.USB_ZC + G.USB_OPEN_H / 2)[1],
          F(-G.LID_W / 2 - 1.2, 0)[0], "3.44（高）", dx=-92, col=(35, 95, 140))
    d.text((902, 366), "USB 壳 8.94×3.26（突出板边 1.35，口中心 z=5.83）", font=f_tiny, fill=(35, 95, 140))
    d.text((830, 468), "内腔宽 18.6 / 板宽 18.1（单边间隙 0.25）；板底 z=3.2、板顶 z=4.2", font=f_tiny, fill=(110, 125, 140))

    # ================= 侧视图（出线侧 +X 壁） =================
    sx, sz = 1070, 980
    def Sd(y, z):
        return (sx + (y - G.OY / 2) * S, sz - z * S)

    def rectS(y0, z0, y1, z1, **kw):
        a = Sd(min(y0, y1), max(z0, z1))
        b = Sd(max(y0, y1), min(z0, z1))
        d.rectangle([a[0], a[1], b[0], b[1]], **kw)

    d.text((830, 512), "侧视图（出线侧 +X 壁）", font=f_mid, fill=(45, 65, 85))
    d.text((830, 548), "卡台锁紧面 z=5.5、45° 斜面、凸出 0.45；卡臂厚 1.0 × 宽 5.0，悬臂 5.5", font=f_tiny, fill=(60, 90, 115))
    rectS(0, 0, G.OY, G.H0, fill=(222, 231, 238), outline=col_line, width=3)
    rectS((G.OY - G.LID_L) / 2, G.H0, (G.OY + G.LID_L) / 2, G.H0 + G.LID_T,
          fill=(206, 220, 232), outline=(50, 100, 145), width=2)
    rectS(G.CATCH_Y - G.CATCH_W / 2, G.CATCH_Z, G.CATCH_Y + G.CATCH_W / 2, G.CATCH_Z + 0.70,
          fill=(120, 160, 195), outline=(80, 110, 135))
    c = Sd(G.CABLE_Y, G.CABLE_Z)
    r = G.CABLE_R * S
    d.ellipse([c[0] - r, c[1] - r, c[0] + r, c[1] + r],
              fill=(180, 210, 230), outline=(30, 95, 140), width=3)
    d.text((1026, 930), "Ø5.4 出线孔（中心 y=20.6，z=6.8）", font=f_tiny, fill=(35, 95, 140))
    # 电路板侧剖
    rectS(G.BOARD_Y0, G.PCB_Z0, G.BOARD_Y1, G.PCB_TOP, outline=col_board, width=2)
    # 卡臂外轮廓（覆盖在卡台外侧）
    arm_z0 = (G.CATCH_Z - 0.45) - G.HOOK_PROJ
    rectS(G.CATCH_Y - G.ARM_W / 2, arm_z0, G.CATCH_Y + G.ARM_W / 2, G.H0,
          outline=(40, 90, 130), width=2)
    d.text((834, 702), "虚线/深色轮廓 = 卡臂", font=f_tiny, fill=(40, 90, 130))
    dim_h(Sd(0, 0)[0], Sd(G.OY, 0)[0], Sd(0, -1.5)[1], "26.0")
    dim_v(Sd(0, G.CABLE_Z - G.CABLE_R)[1], Sd(0, G.CABLE_Z + G.CABLE_R)[1],
          Sd(G.CABLE_Y + G.CABLE_R + 1.5, 0)[0], "5.4", dx=6, col=(35, 95, 140))
    d.text((830, 1036), "板底 z=3.2（中央支撑台面），板顶 z=4.2；线缆贴板顶上方穿过，上盖定位圈底 z=9.7。", font=f_tiny, fill=(90, 105, 120))

    out = HERE / "preview_dims.png"
    canvas.save(out)
    print("written:", out)


if __name__ == "__main__":
    make_preview()
    make_dims()
