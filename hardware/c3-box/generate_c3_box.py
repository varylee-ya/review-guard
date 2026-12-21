#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""ESP32-C3 SuperMini（22.5 x 18.1 mm）USB 供电小盒：底座 + 卡口上盖。

单位：毫米。装配坐标：X=板宽方向（18.1），Y=板长方向（USB 在 +Y 端），Z=高度（Z=0 为底面）。
输出：
  review-guard-c3-base.stl  （底座，已按底面贴热床摆放）
  review-guard-c3-lid.stl   （上盖，已翻转成顶面贴热床的打印姿态）
  review-guard-c3-assembled.stl（装配态，仅供预览/核对，不用于打印）
运行：python generate_c3_box.py   （依赖：pip install manifold3d numpy）
"""
import math
import struct
from pathlib import Path

import numpy as np
from manifold3d import CrossSection, Manifold

OUT_DIR = Path(__file__).resolve().parent

# ---------------- 可调参数（单位 mm） ----------------
# 电路板
BW = 18.10           # 板宽（X）
BL = 22.50           # 板长（Y）
PCB_T = 1.00         # PCB 厚度（常见 1.0/1.2/1.6mm；实测不同时改这里重跑）
USB_PROTRUDE = 1.35  # USB-C 金属壳超出板边的长度
USB_Z_ABOVE_PCB = 1.63  # USB-C 壳中心高出 PCB 顶面（壳高 3.26 / 2）

# 盒体
T = 1.60             # 侧壁 / 端壁厚
FLOOR = 1.60         # 底板厚
GAP_X = 0.25         # 板左右两侧间隙（每侧）
GAP_USB = 0.10       # 板 USB 端板边到内壁距离
GAP_ANT = 0.20       # 板天线端板边到内壁距离（顶住插拔 USB 时的后推力）
PED_H = 1.60         # 中央支撑台高度（底板顶面到板底）
PED_W = 12.0         # 支撑台宽（X）
PED_L = 12.0         # 支撑台长（Y）

# USB-C 开口（圆角矩形，紧贴 Type-C 母座外形 8.94 x 3.26，每边留 0.09 打印间隙）
USB_OPEN_W = 9.12
USB_OPEN_H = 3.44
USB_OPEN_R = 1.50

# 出线孔（5mm 线径，留 0.4 总间隙）：开在 USB 口对面（-Y 端壁）正中，圆心位于分模面 z=H0
CABLE_DIA = 5.40
EXIT_Y0 = -1.0        # 出线半圆切刀沿 Y 的起止（贯穿 -Y 端壁与上盖该处定位圈即可）
EXIT_Y1 = 3.40

# 卡口（两根外置悬臂卡扣，分别位于左右两侧壁外侧正中）
CATCH_Y = None       # None = 自动取 Y 方向中点
CATCH_W = 5.00       # 卡扣宽度（沿 Y）
CATCH_P = 0.45       # 卡台凸出外壁量 / 卡钩搭接量
CATCH_GAP = 0.10     # 盒外壁到卡臂内侧的间隙
CATCH_ABOVE_PCB = 1.30  # 卡台锁紧面（下沿）高出板顶
CATCH_TIP_H = 0.25   # 卡台外端竖直段高度
ARM_T = 1.00         # 卡臂厚度
ARM_W = CATCH_W      # 卡臂宽度

# 上盖
LID_T = 3.40          # 盖板厚：容纳出线孔上半圆 R2.7 后，孔顶到盖顶留 0.7 顶皮
LID_W = 25.80        # 盖板宽（X），两侧各罩住卡臂并留 0.45 边
LID_L = 27.00        # 盖板长（Y），前后各出 0.50
RING_GAP = 0.15      # 内定位圈与内腔单侧间隙
RING_T = 1.20        # 内定位圈壁厚
RING_D = 1.30        # 内定位圈伸入深度

# 板顶压紧块（压在 PCB 顶面靠天线端两侧空位）
PAD_X = 5.60
PAD_Y = 3.40
PAD_W = 2.00
PAD_L = 2.00
PAD_PRESS = 0.05     # 压块比板顶低 0.05，轻压防松

# 被借用打印的合并重叠量，避免共面布尔问题
EPS = 0.05

# ---------------- 派生尺寸 ----------------
IX = BW + 2 * GAP_X
IY = BL + GAP_USB + GAP_ANT
OX = IX + 2 * T
OY = IY + 2 * T
WO = OX / 2.0                 # 外壁面 |x|
PCB_Z0 = FLOOR + PED_H        # 板底面高度（由支撑台决定）
PCB_TOP = PCB_Z0 + PCB_T      # 板顶面高度
# 以下两项都相对板顶取值，改 PCB_T 后其余结构自动跟随，无需手调
H0 = PCB_TOP + 6.80           # 底座上沿高度（内腔留足 5mm 线缆在板上方通过；同时是出线孔圆心高度）
CATCH_Z = PCB_TOP + CATCH_ABOVE_PCB
USB_ZC = PCB_TOP + USB_Z_ABOVE_PCB
BOARD_Y0 = T + GAP_ANT
BOARD_Y1 = BOARD_Y0 + BL
BOARD_YC = (BOARD_Y0 + BOARD_Y1) / 2.0
CATCH_Y = OY / 2.0 if CATCH_Y is None else CATCH_Y
CABLE_R = CABLE_DIA / 2.0
LID_Z0 = H0
TOTAL_H = H0 + LID_T
if LID_T < CABLE_R + 0.6:
    raise SystemExit(f"LID_T={LID_T} 太小：需 > 出线半圆半径 {CABLE_R} + 0.6 顶皮")

AI = WO + CATCH_P + CATCH_GAP   # 卡臂内侧面 |x|
AO = AI + ARM_T                 # 卡臂外侧面 |x|
HOOK_PROJ = CATCH_P + CATCH_GAP - 0.04  # 卡钩向内伸出量（尖端距外壁 0.04）
HOOK_TIP = WO + 0.04


# ---------------- 几何辅助 ----------------
def box(x0, x1, y0, y1, z0, z1):
    return Manifold.cube((x1 - x0, y1 - y0, z1 - z0)).translate((x0, y0, z0))


def rounded_rect_prism(w, h, r, depth):
    """圆角矩形截面（X 宽 w，Y 高 h，圆角 r）沿 +Z 从 0 拉伸 depth。"""
    r = min(r, w / 2.0, h / 2.0)
    parts = [Manifold.cube((w, h - 2 * r, depth)).translate((-w / 2.0, -(h / 2.0) + r, 0))]
    parts.append(Manifold.cube((w - 2 * r, h, depth)).translate((-(w / 2.0) + r, -h / 2.0, 0)))
    for sx in (-1, 1):
        for sy in (-1, 1):
            cyl = Manifold.cylinder(depth, r, r, 48)
            parts.append(cyl.translate((sx * (w / 2.0 - r), sy * (h / 2.0 - r), 0)))
    return Manifold.batch_boolean(parts, __import__("manifold3d").OpType.Add)


def prism_xz(poly_xz, y0, y1):
    """把 XZ 平面多边形沿 Y 从 y0 拉伸到 y1（自动规范为逆时针）。"""
    pts = [(x, -z) for x, z in poly_xz]
    area2 = sum(pts[i][0] * pts[(i + 1) % len(pts)][1] - pts[(i + 1) % len(pts)][0] * pts[i][1]
                for i in range(len(pts)))
    if area2 < 0:
        pts.reverse()
    cs = CrossSection([pts])
    m = cs.extrude(y1 - y0).rotate([-90.0, 0.0, 0.0]).translate((0.0, y0, 0.0))
    return m


def cylinder_x(radius, x0, x1, y, z):
    return Manifold.cylinder(x1 - x0, radius, radius, 64).rotate([0.0, 90.0, 0.0]).translate((x0, y, z))


def cylinder_y(radius, y0, y1, x, z):
    """沿 +Y 从 y0 到 y1 的圆柱（用于 -Y 端壁出线半圆缺口）。"""
    return Manifold.cylinder(y1 - y0, radius, radius, 96).rotate([-90.0, 0.0, 0.0]).translate((x, y0, z))


# ---------------- 底座 ----------------
def build_base():
    outer = box(-WO, WO, 0.0, OY, 0.0, H0)
    cavity = box(-IX / 2.0, IX / 2.0, T, T + IY, FLOOR, H0 + 1.0)
    solid = outer - cavity

    # USB-C 开口：圆角矩形，贯穿 +Y 端壁
    usb = rounded_rect_prism(USB_OPEN_W, USB_OPEN_H, USB_OPEN_R, T + 1.0)
    # 先沿 Z 拉伸，旋转使拉伸方向变为 +Y，再把截面中心放到 (x=0,z=USB_ZC)
    usb = usb.rotate([-90.0, 0.0, 0.0]).translate((0.0, T + IY - 0.5, USB_ZC))
    solid = solid - usb

    # 出线孔下半圆：-Y 端壁（USB 口对面）顶边半圆缺口，圆心在分模面 z=H0
    exit_cut = cylinder_y(CABLE_R, EXIT_Y0, EXIT_Y1, 0.0, H0)
    solid = solid - exit_cut

    # 中央支撑台（板从下方托住，四周空出底部焊点）
    ped = box(-PED_W / 2.0, PED_W / 2.0, BOARD_YC - PED_L / 2.0, BOARD_YC + PED_L / 2.0,
              FLOOR, FLOOR + PED_H)
    solid = solid + ped

    # 左右卡台（45° 导入斜面 + 竖直锁紧面 + 水平承托面）
    z1 = CATCH_Z + CATCH_TIP_H
    z2 = z1 + CATCH_P  # 45° 斜面上端
    y0, y1 = CATCH_Y - CATCH_W / 2.0, CATCH_Y + CATCH_W / 2.0
    for s in (1, -1):
        poly = [
            (s * (WO - 0.20), CATCH_Z),
            (s * (WO + CATCH_P), CATCH_Z),
            (s * (WO + CATCH_P), z1),
            (s * WO, z2),
            (s * (WO - 0.20), z2),
        ]
        solid = solid + prism_xz(poly, y0, y1)
    return solid


# ---------------- 上盖 ----------------
def build_lid_assembled():
    # 盖板
    ly0 = (OY - LID_L) / 2.0
    ly1 = (OY + LID_L) / 2.0
    plate = box(-LID_W / 2.0, LID_W / 2.0, ly0, ly1, H0, H0 + LID_T)

    # 内定位圈（伸入内腔定位，四边 0.15 间隙）
    rox, roy = IX - 2 * RING_GAP, IY - 2 * RING_GAP
    ring_outer = box(-rox / 2.0, rox / 2.0, OY / 2.0 - roy / 2.0, OY / 2.0 + roy / 2.0,
                     H0 - RING_D, H0 + EPS)
    ring_inner = box(-(rox / 2.0 - RING_T), rox / 2.0 - RING_T,
                     OY / 2.0 - (roy / 2.0 - RING_T), OY / 2.0 + (roy / 2.0 - RING_T),
                     H0 - RING_D - 0.5, H0 + EPS + 0.5)
    ring = ring_outer - ring_inner
    solid = plate + ring

    # 两根卡臂 + 卡钩（与卡台锁紧面对应）
    y0, y1 = CATCH_Y - ARM_W / 2.0, CATCH_Y + ARM_W / 2.0
    for s in (1, -1):
        # 卡臂主体：从卡钩斜面下端一直到盖板内 0.1
        arm_z0 = (CATCH_Z - 0.45) - HOOK_PROJ  # 卡钩斜面下端
        if s > 0:
            arm = box(AI, AO, y0, y1, arm_z0, H0 + 0.10)
        else:
            arm = box(-AO, -AI, y0, y1, arm_z0, H0 + 0.10)
        solid = solid + arm
        # 卡钩：竖直内侧面 + 底面 45° 导入斜面
        hook_x0 = s * HOOK_TIP
        hook_x1 = s * (AI + 0.05)
        hook_poly = [
            (hook_x0, CATCH_Z - 0.45),      # 尖端竖直段下沿
            (hook_x0, CATCH_Z),             # 尖端上沿（锁紧面）
            (hook_x1, CATCH_Z),             # 与卡臂内侧重叠 0.05
            (hook_x1, arm_z0),
            (s * AI, arm_z0),               # 45° 斜面下端
        ]
        solid = solid + prism_xz(hook_poly, y0, y1)

    # 板顶压紧块（压在 PCB 顶面靠天线端两侧，避免板在盒内上下松动）
    pad_z1 = H0 + 0.10
    pad_z0 = PCB_TOP - PAD_PRESS
    for s in (1, -1):
        px = s * PAD_X
        pad = box(px - PAD_W / 2.0, px + PAD_W / 2.0, PAD_Y - PAD_L / 2.0, PAD_Y + PAD_L / 2.0,
                  pad_z0, pad_z1)
        solid = solid + pad

    # 出线孔上半圆：与底座缺口在分模面对合成 Ø5.4 整圆；同时切掉该处内定位圈让线缆通过
    solid = solid - cylinder_y(CABLE_R, EXIT_Y0, EXIT_Y1, 0.0, H0)
    return solid


# ---------------- 网格与输出 ----------------
def to_mesh_arrays(m):
    mesh = m.to_mesh()
    verts = np.asarray(mesh.vert_properties, dtype=np.float64)[:, :3]
    tris = np.asarray(mesh.tri_verts, dtype=np.int64)
    return verts[tris]


def write_binary_stl(path, tris, header_text):
    n = len(tris)
    header = header_text.encode("ascii", "replace")[:80].ljust(80, b"\0")
    rec = np.zeros(n, dtype=np.dtype([
        ("n", "<f4", 3), ("a", "<f4", 3), ("b", "<f4", 3), ("c", "<f4", 3), ("attr", "<u2")
    ]))
    a, b, c = tris[:, 0], tris[:, 1], tris[:, 2]
    nrm = np.cross(b - a, c - a)
    ln = np.linalg.norm(nrm, axis=1)
    ln[ln == 0] = 1.0
    rec["n"] = nrm / ln[:, None]
    rec["a"], rec["b"], rec["c"] = a, b, c
    with open(path, "wb") as f:
        f.write(header)
        f.write(struct.pack("<I", n))
        f.write(rec.tobytes())


def check(name, m, tris=None):
    vol = m.volume()
    bb = m.bounding_box()
    if tris is None:
        tris = to_mesh_arrays(m)
    # 每条无向边应出现恰好 2 次（闭合性检查）
    v = np.round(tris.reshape(-1, 3), 4)
    edges = {}
    for t in tris:
        for i in range(3):
            a = tuple(np.round(t[i], 4))
            b = tuple(np.round(t[(i + 1) % 3], 4))
            k = (a, b) if a <= b else (b, a)
            edges[k] = edges.get(k, 0) + 1
    bad = sum(1 for c in edges.values() if c != 2)
    # 体积积分校验（与 manifold 自身体积对比）
    a, b, c = tris[:, 0], tris[:, 1], tris[:, 2]
    v2 = float(np.sum(np.einsum("ij,ij->i", a, np.cross(b, c))) / 6.0)
    print(f"[{name}] tris={len(tris)} manifold_vol={vol:.2f} mesh_vol={v2:.2f} "
          f"bbox=({bb[0]:.2f},{bb[1]:.2f},{bb[2]:.2f})-({bb[3]:.2f},{bb[4]:.2f},{bb[5]:.2f}) open_edges={bad}")
    if m.status().name != "NoError":
        raise SystemExit(f"{name}: manifold status {m.status()}")
    if bad:
        raise SystemExit(f"{name}: 网格不闭合 ({bad} 条异常边)")
    if abs(v2 - vol) / max(vol, 1e-9) > 1e-4:
        raise SystemExit(f"{name}: 体积不一致 {vol} vs {v2}")
    return tris


def main():
    base = build_base()
    lid = build_lid_assembled()

    # 装配干涉检查：底座与上盖（装配态）不应相交
    inter = base ^ lid
    print(f"[检查] 底座∩上盖 干涉体积 = {inter.volume():.4f} mm^3 (应为 0)")
    if inter.volume() > 0.01:
        raise SystemExit("底座与上盖存在几何干涉，请检查参数！")

    t_base = check("base", base)
    t_lid_asm = check("lid_asm", lid)

    # 上盖翻转为打印姿态（顶面贴床）
    bb = lid.bounding_box()
    lid_print = lid.rotate([180.0, 0.0, 0.0])
    bb2 = lid_print.bounding_box()
    lid_print = lid_print.translate((0.0, 0.0, -bb2[2]))
    t_lid = check("lid_print", lid_print)

    write_binary_stl(OUT_DIR / "review-guard-c3-base.stl", t_base,
                     f"review-guard C3 mini box BASE {OX:.1f}x{OY:.1f}x{H0:.1f}mm PETG")
    write_binary_stl(OUT_DIR / "review-guard-c3-lid.stl", t_lid,
                     f"review-guard C3 mini box LID {LID_W:.1f}x{LID_L:.1f}mm PETG print top-down")
    write_binary_stl(OUT_DIR / "review-guard-c3-assembled.stl", np.concatenate([t_base, t_lid_asm]),
                     "review-guard C3 mini box ASSEMBLED (preview only)")

    print()
    print("=== 设计尺寸 ===")
    print(f"电路板: {BW:.2f} x {BL:.2f} x {PCB_T:.2f} mm；USB 突出 {USB_PROTRUDE:.2f} mm")
    print(f"盒子外形: {OX:.2f} x {OY:.2f} x {TOTAL_H:.2f} mm（底座高 {H0:.2f} + 盖厚 {LID_T:.2f}）")
    print(f"内腔: {IX:.2f} x {IY:.2f} x {H0 - FLOOR:.2f} mm（长x宽x高）")
    print(f"电路板位置: 宽 x=±{BW/2:.2f}（单边间隙 {GAP_X:.2f}）；长 y={BOARD_Y0:.2f}~{BOARD_Y1:.2f}，"
          f"板底 z={PCB_Z0:.2f}，板顶 z={PCB_TOP:.2f}")
    print(f"USB-C 开口: {USB_OPEN_W:.2f} x {USB_OPEN_H:.2f} mm 圆角 R{USB_OPEN_R:.2f}，"
          f"中心 z={USB_ZC:.2f}；USB 口前端距外表面内缩 {(OY - (BOARD_Y1 + USB_PROTRUDE)):.2f} mm")
    print(f"出线孔: Ø{CABLE_DIA:.2f} mm，-Y 端壁（USB 口对面）x=0，圆心 z={H0:.2f}（分模面）；"
          f"底座下半圆 + 上盖上半圆（R{CABLE_R:.2f}），孔顶到盖顶留 {TOTAL_H - H0 - CABLE_R:.2f} mm")
    print(f"支撑台: {PED_W:.1f} x {PED_L:.1f} mm，台面 z={PCB_Z0:.2f}")
    print(f"卡口: 两侧外壁，卡台凸出 {CATCH_P:.2f}，锁紧面 z={CATCH_Z:.2f}，卡臂厚 {ARM_T:.2f} × 宽 {ARM_W:.2f}，"
          f"有效悬臂长 {H0 - CATCH_Z:.2f} mm")
    print(f"上盖: {LID_W:.2f} x {LID_L:.2f} x {LID_T:.2f} mm + 定位圈深 {RING_D:.2f}（单侧间隙 {RING_GAP:.2f}）")


if __name__ == "__main__":
    main()
