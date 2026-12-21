#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 200mm WS2812B 灯带 + 1mm 磨砂亚克力灯板的 PETG 打印盒 STL。

单位：毫米。坐标系：X=长度方向，Y=宽度方向，Z=高度方向（Z=0 为打印底面）。
运行：python generate_lightbox.py
"""
import math
import struct
from pathlib import Path

OUT_DIR = Path(__file__).resolve().parent

# ---------------- 可调参数（单位 mm） ----------------
L = 206.0            # 盒子总长（内腔长 201.2，可放宽 200mm 灯带）
W = 14.0             # 盒子外宽
H = 10.4             # 盒子总高
TW = 2.4             # 两端壁厚
BASE = 1.8           # 底板厚
SIDE = 2.2           # 侧壁厚（外壁到内腔）
GROOVE_D = 1.0       # 亚克力插槽深度（从内腔壁向外凹）
GROOVE_BOT = 7.9     # 插槽底面高度（= 有任务/新任务混光腔顶）
GROOVE_H = 1.3       # 插槽高度（亚克力厚 1.0，留 0.3 间隙）
LIP_OVERHANG = 0.7   # 顶部压边单侧悬挑（从插槽外侧壁内沿向腔内伸出；越小越好打）
LIP_CHAMFER = 0.4    # 压边下内沿 45° 倒角（减小最差悬垂并作亚克力导入）
WIRE_DIA = 5.6       # 出线孔直径（线径 5mm，留 0.6mm 间隙）
WIRE_CY = W / 2.0    # 出线孔横向中心
WIRE_CZ = 4.6        # 出线孔高度中心
OVERLAP = 0.05       # 三部分壳体轻微重叠，确保切片软件稳定合并

# 派生尺寸
INNER_W = W - 2 * SIDE                 # 9.6
INNER_L = L - 2 * TW                   # 201.2
SLOT_TOP = GROOVE_BOT + GROOVE_H       # 9.2
SLOT_W = INNER_W + 2 * GROOVE_D        # 11.6
LIP_W = SIDE - GROOVE_D                # 1.2（插槽外侧剩余壁厚）
ACRYLIC_W = SLOT_W - 0.4               # 推荐亚克力宽 11.2
ACRYLIC_L = L - TW - 0.6               # 推荐亚克力长 203.0（外侧留 0.6mm 凹位）
LIP_IN_L = LIP_W + LIP_OVERHANG        # 1.9 左侧压边内沿
LIP_IN_R = W - LIP_W - LIP_OVERHANG    # 12.1 右侧压边内沿
OPEN_TOP_W = LIP_IN_R - LIP_IN_L       # 10.2 顶部透光窗宽度
ACRYLIC_COVER = LIP_IN_L - (W - ACRYLIC_W) / 2.0   # 灯板每侧被压边遮住 0.5mm


# ---------------- 网格基础 ----------------
def tri(a, b, c):
    return (tuple(a), tuple(b), tuple(c))


def quad(a, b, c, d):
    """四边形拆两个三角形"""
    return [tri(a, b, c), tri(a, c, d)]


def signed_volume(tris):
    v = 0.0
    for a, b, c in tris:
        v += (
            a[0] * (b[1] * c[2] - b[2] * c[1])
            - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
        ) / 6.0
    return v


def flip(tris):
    return [(a, c, b) for a, b, c in tris]


def check_shell(name, tris):
    """检查封闭性（每条无向边恰好出现 2 次）与体积"""
    edges = {}
    for a, b, c in tris:
        for p, q in ((a, b), (b, c), (c, a)):
            k = (tuple(round(x, 4) for x in p), tuple(round(x, 4) for x in q))
            k2 = (k[1], k[0])
            edges[k] = edges.get(k, 0) + 1
            edges[k2] = edges.get(k2, 0) + 1
    bad = 0
    # 每个有向边应恰好出现一次（无向边总共出现 2 次 => 有向匹配）
    for a, b, c in tris:
        for p, q in ((a, b), (b, c), (c, a)):
            k = (tuple(round(x, 4) for x in p), tuple(round(x, 4) for x in q))
            # 反向边也应存在
            kr = (k[1], k[0])
            if kr not in edges:
                bad += 1
    vol = signed_volume(tris)
    print(f"[{name}] tris={len(tris)} vol={vol:.3f} mm^3 open_edges={bad}")
    if bad:
        raise SystemExit(f"{name}: 存在未闭合边 {bad}")
    return vol


def ear_clip(poly):
    """简单多边形耳剪三角剖分，poly 为 CCW 的 [(y,z),...]，返回顶点下标三角。"""
    pts = list(poly)
    n = len(pts)
    idx = list(range(n))
    out = []

    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    def inside(p, a, b, c):
        d1 = cross(a, b, p)
        d2 = cross(b, c, p)
        d3 = cross(c, a, p)
        neg = d1 < -1e-9 or d2 < -1e-9 or d3 < -1e-9
        pos = d1 > 1e-9 or d2 > 1e-9 or d3 > 1e-9
        return not (neg and pos)

    guard = 0
    while len(idx) > 3 and guard < 1000:
        guard += 1
        found = False
        m = len(idx)
        for k in range(m):
            i0, i1, i2 = idx[(k - 1) % m], idx[k], idx[(k + 1) % m]
            a, b, c = pts[i0], pts[i1], pts[i2]
            if cross(a, b, c) <= 1e-9:
                continue
            if any(inside(pts[j], a, b, c) for j in idx if j not in (i0, i1, i2)):
                continue
            out.append((i0, i1, i2))
            idx.pop(k)
            found = True
            break
        if not found:
            raise RuntimeError("ear clipping failed")
    if len(idx) == 3:
        out.append((idx[0], idx[1], idx[2]))
    return out


def extrude_profile(profile_cz, x0, x1):
    """将 (y,z) CCW 简单多边形沿 X 从 x0 拉伸到 x1 成闭合网格。"""
    tris = []
    idx = ear_clip(profile_cz)
    for i, j, k in idx:
        p, q, r = profile_cz[i], profile_cz[j], profile_cz[k]
        # 后端面（x1，法向 +X）：CCW (y,z)
        tris.append(tri((x1, p[0], p[1]), (x1, q[0], q[1]), (x1, r[0], r[1])))
        # 前端面（x0，法向 -X）：反向
        tris.append(tri((x0, p[0], p[1]), (x0, r[0], r[1]), (x0, q[0], q[1])))
    n = len(profile_cz)
    for i in range(n):
        p = profile_cz[i]
        q = profile_cz[(i + 1) % n]
        A = (x0, p[0], p[1])
        B = (x1, p[0], p[1])
        C = (x1, q[0], q[1])
        D = (x0, q[0], q[1])
        # 外侧壁：法向朝多边形右侧
        tris.extend([tri(A, C, B), tri(A, D, C)])
    return tris


# ---------------- 三部分壳体 ----------------
def channel_profile():
    """主槽横截面（YZ 平面，CCW）。"""
    left = SIDE
    right = W - SIDE
    gl = left - GROOVE_D          # 1.2 左侧插槽外沿（压边支承边）
    gr = right + GROOVE_D         # 12.8 右侧插槽外沿
    lip = SLOT_TOP                # 9.2 压边下表面（= 插槽上沿）
    ll = LIP_IN_L                 # 1.9 左侧压边内沿
    lr = LIP_IN_R                 # 12.1 右侧压边内沿
    c = LIP_CHAMFER               # 0.4 下内沿倒角
    return [
        (0.0, 0.0),
        (W, 0.0),
        (W, H),
        (lr, H),
        (lr, lip + c),
        (lr + c, lip),
        (gr, lip),
        (gr, GROOVE_BOT),
        (right, GROOVE_BOT),
        (right, BASE),
        (left, BASE),
        (left, GROOVE_BOT),
        (gl, GROOVE_BOT),
        (gl, lip),
        (ll - c, lip),
        (ll, lip + c),
        (ll, H),
        (0.0, H),
    ]


def channel_mesh():
    return extrude_profile(channel_profile(), TW, L - TW)


def insertion_end_mesh():
    """出灯板插入端壁：外框 14x10.4，中央贯穿插槽 11.6x1.3（顶桥 1.2 厚）。
    截面为环形框，拆成 4 个矩形铺成前后端面；外边界与槽内壁单独成面。"""
    x0 = L - TW - OVERLAP
    x1 = L
    yl = W / 2 - SLOT_W / 2       # 1.2
    yr = W / 2 + SLOT_W / 2       # 12.8
    zb, zt = GROOVE_BOT, SLOT_TOP

    # 用四块矩形覆盖框体区域：底板、顶板、左柱、右柱
    rects = [
        (0.0, W, 0.0, zb),        # 底板
        (0.0, W, zt, H),          # 顶板（桥，厚 H-zt = 1.2）
        (0.0, yl, zb, zt),        # 左柱
        (yr, W, zb, zt),          # 右柱
    ]
    tris = []
    # 前后端面（每块矩形两三角）
    for ya, yb, za, zb2 in rects:
        # 后端面 x1（法向 +X）：CCW (y,z)
        tris.append(tri((x1, ya, za), (x1, yb, za), (x1, yb, zb2)))
        tris.append(tri((x1, ya, za), (x1, yb, zb2), (x1, ya, zb2)))
        # 前端面 x0（法向 -X）：反向
        tris.append(tri((x0, ya, za), (x0, yb, zb2), (x0, yb, za)))
        tris.append(tri((x0, ya, za), (x0, ya, zb2), (x0, yb, zb2)))

    def wall(p, q):
        A = (x0, p[0], p[1])
        B = (x1, p[0], p[1])
        C = (x1, q[0], q[1])
        D = (x0, q[0], q[1])
        tris.extend([tri(A, C, B), tri(A, D, C)])

    # 外边界 CCW（材料在左侧）
    outer = [(0.0, 0.0), (W, 0.0), (W, H), (0.0, H)]
    for i in range(4):
        wall(outer[i], outer[(i + 1) % 4])
    # 槽内壁：沿孔边界顺时针（材料在左侧）
    hole = [(yl, zb), (yl, zt), (yr, zt), (yr, zb)]
    for i in range(4):
        wall(hole[i], hole[(i + 1) % 4])
    return tris


def wire_end_mesh():
    """出线端壁：0..TW，外框 14x10.4，开 Ø5.6 圆形出线孔。
    圆孔处用射线连接圆环与矩形外框，构成完整闭合网格。"""
    x0, x1 = 0.0, TW + OVERLAP
    cy, cz = WIRE_CY, WIRE_CZ
    r = WIRE_DIA / 2.0
    seg = 64
    angles = [i * 2 * math.pi / seg for i in range(seg)]
    # 加入射向四角的角度，保证外边界为精确矩形
    for (yc, zc) in ((0.0, 0.0), (W, 0.0), (W, H), (0.0, H)):
        a = math.atan2(zc - cz, yc - cy) % (2 * math.pi)
        angles.append(a)
    angles = sorted(angles)
    # 去重（1e-7 rad）
    uniq = []
    for a in angles:
        if not uniq or abs(a - uniq[-1]) > 1e-7:
            uniq.append(a)
    if abs((uniq[0] + 2 * math.pi) - uniq[-1]) < 1e-7:
        uniq.pop()
    angles = uniq
    n = len(angles)

    def ray_hit(a):
        dx, dz = math.cos(a), math.sin(a)
        cand = []
        if dx > 1e-12:
            cand.append(((W - cy) / dx, W, cz + (W - cy) / dx * dz))
        elif dx < -1e-12:
            cand.append(((0 - cy) / dx, 0.0, cz + (0 - cy) / dx * dz))
        if dz > 1e-12:
            cand.append(((H - cz) / dz, cy + (H - cz) / dz * dx, H))
        elif dz < -1e-12:
            cand.append(((0 - cz) / dz, cy + (0 - cz) / dz * dx, 0.0))
        t, y, z = min(cand, key=lambda v: v[0])
        # 夹紧到外框范围，消除浮点误差
        y = min(max(y, 0.0), W)
        z = min(max(z, 0.0), H)
        return (y, z)

    Hpts = [(cy + r * math.cos(a), cz + r * math.sin(a)) for a in angles]
    Opts = [ray_hit(a) for a in angles]

    tris = []
    for i in range(n):
        j = (i + 1) % n
        hi, hj = Hpts[i], Hpts[j]
        oi, oj = Opts[i], Opts[j]
        # 后端面 x1（+X）：CCW 环形四边形 [hi, oi, oj, hj]
        tris.append(tri((x1, hi[0], hi[1]), (x1, oi[0], oi[1]), (x1, oj[0], oj[1])))
        tris.append(tri((x1, hi[0], hi[1]), (x1, oj[0], oj[1]), (x1, hj[0], hj[1])))
        # 前端面 x0（-X）：反向
        tris.append(tri((x0, hi[0], hi[1]), (x0, oj[0], oj[1]), (x0, oi[0], oi[1])))
        tris.append(tri((x0, hi[0], hi[1]), (x0, hj[0], hj[1]), (x0, oj[0], oj[1])))
        # 圆孔内壁：法向指向孔中心
        A = (x0, hi[0], hi[1])
        B = (x1, hi[0], hi[1])
        C = (x1, hj[0], hj[1])
        D = (x0, hj[0], hj[1])
        tris.extend([tri(A, B, C), tri(A, C, D)])
        # 外边界侧壁：外边界 CCW，外法向朝右
        A = (x0, oi[0], oi[1])
        B = (x1, oi[0], oi[1])
        C = (x1, oj[0], oj[1])
        D = (x0, oj[0], oj[1])
        tris.extend([tri(A, C, B), tri(A, D, C)])
    return tris, n, r


def write_binary_stl(path, tris):
    with open(path, "wb") as f:
        header = b"review-guard lightbox PETG enclosure (mm)"
        f.write(header.ljust(80, b"\0"))
        f.write(struct.pack("<I", len(tris)))
        for a, b, c in tris:
            ux, uy, uz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
            vx, vy, vz = c[0] - a[0], c[1] - a[1], c[2] - a[2]
            nx, ny, nz = uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx
            ln = math.sqrt(nx * nx + ny * ny + nz * nz) or 1.0
            nx, ny, nz = nx / ln, ny / ln, nz / ln
            f.write(struct.pack("<12fH", nx, ny, nz,
                                a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2], 0))


def main():
    # 1) 主槽
    ch = channel_mesh()
    vol_ch = check_shell("channel", ch)
    # 理论体积：外轮廓减去 内腔 + 两侧插槽 + 顶部透光窗（含压边倒角）
    area_outer = W * H
    area_cavity = INNER_W * (GROOVE_BOT - BASE)           # 9.6 * 6.1
    area_slot = SLOT_W * GROOVE_H                         # 11.6 * 1.3
    area_top_open = OPEN_TOP_W * (H - SLOT_TOP) + 2 * 0.5 * LIP_CHAMFER ** 2
    area_empty = area_cavity + area_slot + area_top_open
    exp_ch = (area_outer - area_empty) * (L - 2 * TW)
    print(f"  channel expected vol ≈ {exp_ch:.1f}")

    # 2) 出线端壁
    we, nseg, r = wire_end_mesh()
    vol_we = check_shell("wire_end", we)
    exp_we = (W * H - math.pi * r * r) * (TW + OVERLAP)
    print(f"  wire_end expected vol ≈ {exp_we:.1f}")

    # 3) 插入端壁
    ie = insertion_end_mesh()
    vol_ie = check_shell("insert_end", ie)
    exp_ie = (W * H - SLOT_W * GROOVE_H) * (TW + OVERLAP)
    print(f"  insert_end expected vol ≈ {exp_ie:.1f}")

    for name, v, e in (("channel", vol_ch, exp_ch), ("wire_end", vol_we, exp_we), ("insert_end", vol_ie, exp_ie)):
        if abs(v - e) / e > 0.02:
            raise SystemExit(f"{name} 体积偏差过大: {v:.1f} vs {e:.1f}")

    all_tris = we + ch + ie
    out = OUT_DIR / "review-guard-lightbox.stl"
    write_binary_stl(out, all_tris)
    print("written:", out, len(all_tris), "triangles", out.stat().st_size, "bytes")
    print()
    print("=== 设计尺寸 ===")
    print(f"盒子外形: {L:.1f} x {W:.1f} x {H:.1f} mm")
    print(f"内腔: {INNER_L:.1f} x {INNER_W:.1f} x {GROOVE_BOT - BASE:.2f} mm（长x宽x高）")
    print(f"灯带安装位: {INNER_L:.1f} x {INNER_W:.1f}，适配 200 x 8mm 灯带")
    print(f"亚克力插槽: 宽 {SLOT_W:.1f} x 高 {GROOVE_H:.1f} mm，深 {GROOVE_D:.1f} mm（两侧），底高 {GROOVE_BOT:.1f}")
    print(f"顶部压边: 单侧悬挑 {LIP_OVERHANG:.1f} mm + 下内沿 {LIP_CHAMFER:.1f}x45° 倒角；透光窗宽 {OPEN_TOP_W:.1f} mm，灯板每侧被遮 {ACRYLIC_COVER:.1f} mm")
    print(f"灯板推荐尺寸: {ACRYLIC_L:.1f} x {ACRYLIC_W:.1f} x 1.0 mm（长x宽x厚）")
    print(f"出线孔: Ø{WIRE_DIA:.1f} mm，中心 y={WIRE_CY:.1f}, z={WIRE_CZ:.1f}")
    print(f"插槽端壁桥厚: {H - SLOT_TOP:.1f} mm；出线孔上沿 z={WIRE_CZ + WIRE_DIA / 2:.1f}（灯板底 {GROOVE_BOT:.1f}）")


if __name__ == "__main__":
    main()
