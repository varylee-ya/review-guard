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

# 内卡口：盒内壁上的锁定凹槽 + 上盖内侧的弹性卡扣（全部藏在内腔里，上盖与底座同轮廓、无外凸）
CATCH_Y = None          # None = 自动取 Y 方向中点
CATCH_W = 5.00          # 卡扣宽度（沿 Y）
POCKET_D = 0.35         # 内壁凹槽深度（向壁内凹，不占内腔净宽；≥ 搭接量 + 0.10）
POCKET_ABOVE_PCB = 1.90 # 凹槽顶面（锁紧面）高出板顶
POCKET_H = 1.00         # 凹槽高度
HOOK_PLAY = 0.03        # 扣合后卡钩与锁紧面的竖直间隙（越小越“扣严”）
HOOK_OVERLAP = 0.20     # 卡钩顶面搭在锁紧面上的宽度（搭接量；减小可降低卡臂弯曲应变，防掰断）
HOOK_TIP_H = 0.30       # 卡钩外端竖直段高度（加厚卡钩尖端，防钩尖崩裂）
HOOK_RAMP_DEG = 20.0    # 卡钩顶面释放斜面（相对水平；平拉可退扣，角度越小越牢）
TAB_GAP = 0.10          # 卡臂外侧面到内壁的间隙（越小，合盖时卡臂需要内收的量越小）
ARM_T = 0.85            # 卡臂厚度（约 0.4 喷嘴两圈壁，太厚反而应变大、易断）
ARM_W = CATCH_W         # 卡臂宽度
SLOT_GAP = 0.50         # 定位圈在卡臂两侧的让位槽宽（让卡臂能独立弹性变形）
RELEASE_D = 2.00        # 侧壁解锁小孔直径（细针伸入顶开卡扣即可开盖）
ROOT_FILLET = 1.20      # 卡臂根部内侧三角加强筋（45° 过渡，消除根部尖角应力集中）
RIB_GAP = 0.65          # 卡臂内侧限位筋与卡臂的间隙（允许正常内收，防止用力过猛掰断）
RIB_T = 0.80            # 限位筋厚度

# 上盖（盖板外轮廓 = 底座外轮廓 OX × OY，俯视完全重合）
LID_T = 3.40          # 盖板厚：容纳出线孔上半圆 R2.7 后，孔顶到盖顶留 0.7 顶皮
RING_GAP = 0.15       # 内定位圈与内腔单侧间隙
RING_T = 1.20         # 内定位圈壁厚
RING_D = 1.30         # 内定位圈伸入深度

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
LOCK_Z = PCB_TOP + POCKET_ABOVE_PCB   # 凹槽顶面 = 卡钩锁紧面
USB_ZC = PCB_TOP + USB_Z_ABOVE_PCB
BOARD_Y0 = T + GAP_ANT
BOARD_Y1 = BOARD_Y0 + BL
BOARD_YC = (BOARD_Y0 + BOARD_Y1) / 2.0
CATCH_Y = OY / 2.0 if CATCH_Y is None else CATCH_Y
CABLE_R = CABLE_DIA / 2.0
LID_Z0 = H0
TOTAL_H = H0 + LID_T
LID_W = OX                     # 上盖与底座同轮廓（仅为兼容旧脚本保留变量）
LID_L = OY
if LID_T < CABLE_R + 0.6:
    raise SystemExit(f"LID_T={LID_T} 太小：需 > 出线半圆半径 {CABLE_R} + 0.6 顶皮")

# 内卡口派生尺寸
POCKET_Z0 = LOCK_Z - POCKET_H
TAB_OUT = IX / 2.0 - TAB_GAP          # 卡臂外侧面 |x|
TAB_IN = TAB_OUT - ARM_T              # 卡臂内侧面 |x|
HOOK_X = IX / 2.0 + HOOK_OVERLAP      # 卡钩尖端 |x|（伸进内壁凹槽内）
HOOK_PROJ = HOOK_X - TAB_OUT          # 卡钩自卡臂外侧面的伸出量
HOOK_Z_EDGE = LOCK_Z - HOOK_PLAY      # 卡钩顶面在凹槽口（内壁面 x=IX/2）处的高度
HOOK_TAN = math.tan(math.radians(HOOK_RAMP_DEG))
HOOK_Z_IN = HOOK_Z_EDGE + (IX / 2.0 - TAB_OUT) * HOOK_TAN     # 卡钩顶面在卡臂外侧处的高度
HOOK_Z_TIP = HOOK_Z_EDGE - (HOOK_X - IX / 2.0) * HOOK_TAN     # 卡钩尖端顶面高度
HOOK_BOT = HOOK_Z_TIP - HOOK_TIP_H - HOOK_PROJ                 # 卡钩下沿（45° 导入斜面下端）
if HOOK_BOT <= POCKET_Z0 + 0.05:
    raise SystemExit(f"卡钩下沿 {HOOK_BOT:.2f} 低于凹槽底 {POCKET_Z0:.2f}，请增大 POCKET_H 或减小卡钩尺寸")
if HOOK_BOT <= PCB_TOP + 0.50:
    raise SystemExit(f"卡钩下沿 {HOOK_BOT:.2f} 离板顶太近（板顶 {PCB_TOP:.2f}），请抬高 POCKET_ABOVE_PCB")
if IX / 2.0 + POCKET_D < HOOK_X + 0.10:
    raise SystemExit("凹槽深度不足：需 POCKET_D ≥ 搭接量 + 0.10")
if HOOK_Z_IN - HOOK_Z_EDGE >= 0.25:
    raise SystemExit("卡钩顶面高于凹槽顶过多，可能干涉内壁")
# 合盖/开盖时卡臂需要的内收量（卡钩伸出量）必须小于限位筋间隙，否则正常扣合就会顶到限位筋
ARM_TRAVEL = HOOK_X - TAB_OUT
if ARM_TRAVEL >= RIB_GAP - 0.15:
    raise SystemExit(f"卡臂内收量 {ARM_TRAVEL:.2f} 接近限位筋间隙 {RIB_GAP:.2f}，请增大 RIB_GAP")
if TAB_OUT - ARM_T - RIB_GAP - RIB_T <= -IX / 2.0 + 0.5:
    raise SystemExit("限位筋过厚，已接近内腔中线")
RIB_X0 = TAB_IN - RIB_GAP          # 限位筋朝卡臂一侧的表面 |x|
RIB_X1 = RIB_X0 - RIB_T            # 限位筋内侧表面 |x|
RIB_Z0 = HOOK_Z_EDGE               # 限位筋下端（与卡钩顶面同高，避免挡到卡钩）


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

    # 内壁锁紧凹槽（左右内壁各一个，不凸入内腔，不影响电路板放入）
    y0, y1 = CATCH_Y - CATCH_W / 2.0, CATCH_Y + CATCH_W / 2.0
    for s in (1, -1):
        if s > 0:
            px0, px1 = IX / 2.0 - 0.20, IX / 2.0 + POCKET_D
        else:
            px0, px1 = -(IX / 2.0 + POCKET_D), -(IX / 2.0 - 0.20)
        solid = solid - box(px0, px1, y0, y1, POCKET_Z0, LOCK_Z)
        # 解锁孔：侧壁外表面 → 凹槽，细针伸入顶开卡扣
        hz = (HOOK_BOT + HOOK_Z_EDGE) / 2.0
        if s > 0:
            hx0, hx1 = IX / 2.0 + POCKET_D - 0.25, WO + 0.5
        else:
            hx0, hx1 = -(WO + 0.5), -(IX / 2.0 + POCKET_D - 0.25)
        solid = solid - cylinder_x(RELEASE_D / 2.0, hx0, hx1, CATCH_Y, hz)
    return solid


# ---------------- 上盖 ----------------
def build_lid_assembled():
    # 盖板：与底座外轮廓完全一致（OX × OY），无任何外凸
    plate = box(-WO, WO, 0.0, OY, H0, H0 + LID_T)

    # 内定位圈（伸入内腔定位，四边 0.15 间隙）
    rox, roy = IX - 2 * RING_GAP, IY - 2 * RING_GAP
    ring_outer = box(-rox / 2.0, rox / 2.0, OY / 2.0 - roy / 2.0, OY / 2.0 + roy / 2.0,
                     H0 - RING_D, H0 + EPS)
    ring_inner = box(-(rox / 2.0 - RING_T), rox / 2.0 - RING_T,
                     OY / 2.0 - (roy / 2.0 - RING_T), OY / 2.0 + (roy / 2.0 - RING_T),
                     H0 - RING_D - 0.5, H0 + EPS + 0.5)
    ring = ring_outer - ring_inner

    # 两根内卡臂（从盖板向下伸入内腔）+ 卡钩；卡臂两侧在定位圈上开让位槽，使卡臂可独立弹性变形
    y0, y1 = CATCH_Y - ARM_W / 2.0, CATCH_Y + ARM_W / 2.0
    for s in (1, -1):
        if s > 0:
            sx0, sx1 = TAB_IN - ROOT_FILLET - 0.35, TAB_OUT + 0.35
        else:
            sx0, sx1 = -(TAB_OUT + 0.35), -(TAB_IN - ROOT_FILLET - 0.35)
        slot = box(sx0, sx1, y0 - SLOT_GAP, y1 + SLOT_GAP, H0 - RING_D - 0.30, H0 - 0.01)
        ring = ring - slot
    solid = plate + ring
    for s in (1, -1):
        # 卡臂：根部内侧带 45° 三角加强筋（将根部弯矩分散到更长的斜边上，避免根部尖角一掰就断）
        arm_poly = [
            (s * TAB_IN, HOOK_BOT),
            (s * TAB_OUT, HOOK_BOT),
            (s * TAB_OUT, H0 + 0.10),
            (s * (TAB_IN - ROOT_FILLET), H0 + 0.10),
            (s * TAB_IN, H0 - ROOT_FILLET),
        ]
        solid = solid + prism_xz(arm_poly, y0, y1)
        # 卡钩：缓坡锁紧顶面（约 20° 释放斜面）+ 外端竖直段 + 45° 导入斜面
        xa = TAB_IN + 0.20
        hook_poly = [
            (s * xa, HOOK_Z_IN),
            (s * HOOK_X, HOOK_Z_TIP),
            (s * HOOK_X, HOOK_Z_TIP - HOOK_TIP_H),
            (s * TAB_OUT, HOOK_BOT),
            (s * xa, HOOK_BOT),
        ]
        solid = solid + prism_xz(hook_poly, y0, y1)
        # 限位筋：从盖板向下伸到卡钩上方，位于卡臂内侧留 RIB_GAP 间隙；卡臂内收超过间隙即被挡住，
        # 正常扣合（内收 ARM_TRAVEL）不接触，防止用针/手指顶过头把卡臂掰断
        rx0, rx1 = sorted((s * RIB_X0, s * RIB_X1))
        solid = solid + box(rx0, rx1, y0, y1, RIB_Z0, H0 + 0.10)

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
                     f"review-guard C3 mini box LID {OX:.1f}x{OY:.1f}mm PETG print top-down")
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
    print(f"内卡口: 内壁凹槽深 {POCKET_D:.2f}、高 {POCKET_H:.2f}（z={POCKET_Z0:.2f}~{LOCK_Z:.2f}），"
          f"上盖内卡臂厚 {ARM_T:.2f} × 宽 {ARM_W:.2f}，卡钩伸出 {HOOK_PROJ:.2f}、搭接 {HOOK_OVERLAP:.2f}，"
          f"扣合间隙 {HOOK_PLAY:.2f}、顶面释放斜角 {HOOK_RAMP_DEG:.0f}°；侧壁 Ø{RELEASE_D:.1f} 解锁孔")
    print(f"防断加强: 卡臂根部 {ROOT_FILLET:.2f} 三角加强筋；内侧限位筋间隙 {RIB_GAP:.2f}（正常扣合内收 {ARM_TRAVEL:.2f}），"
          f"卡臂估算最大弯曲应变约 {3 * ARM_T * ARM_TRAVEL / (2 * (H0 - HOOK_Z_EDGE + 0.8) ** 2) * 100:.2f}%")
    print(f"上盖: {OX:.2f} x {OY:.2f} x {LID_T:.2f} mm（与底座同轮廓，俯视完全重合）+ 定位圈深 {RING_D:.2f}"
          f"（单侧间隙 {RING_GAP:.2f}）+ 内卡臂；出线孔上半圆在 -Y 端壁")


if __name__ == "__main__":
    main()
