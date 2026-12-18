#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""把 assets/icon.ico 作为图标资源注入到已编译好的 exe（资源 ID 1）。

Windows 资源管理器/任务栏显示的 exe 图标、以及设置窗口标题栏图标都取自这里。
不需要 rc.exe：直接调用 kernel32 的 BeginUpdateResourceW / UpdateResourceW。

用法：python scripts/embed_icon.py [exe路径] [ico路径]
默认：dist/review-guard.exe 与 assets/icon.ico
注意：exe 必须未被运行，否则会因文件占用失败。
"""
import ctypes
import os
import struct
import sys
from ctypes import wintypes

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def load_ico(path):
    data = open(path, "rb").read()
    if len(data) < 6:
        raise SystemExit("图标文件无效")
    reserved, typ, count = struct.unpack_from("<HHH", data, 0)
    if reserved != 0 or typ != 1 or count == 0:
        raise SystemExit("不是有效的 ICO 文件")
    entries = []
    for i in range(count):
        w, h, cc, res, planes, bits, size, off = struct.unpack_from("<BBBBHHII", data, 6 + 16 * i)
        entries.append((w, h, bits, size, data[off:off + size]))
    return entries


def embed(exe_path, ico_path, res_id=1):
    entries = load_ico(ico_path)
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.BeginUpdateResourceW.argtypes = [wintypes.LPCWSTR, wintypes.BOOL]
    k32.BeginUpdateResourceW.restype = wintypes.HANDLE
    k32.UpdateResourceW.argtypes = [
        wintypes.HANDLE,
        ctypes.c_void_p,
        ctypes.c_void_p,
        wintypes.WORD,
        ctypes.c_void_p,
        wintypes.DWORD,
    ]
    k32.UpdateResourceW.restype = wintypes.BOOL
    k32.EndUpdateResourceW.argtypes = [wintypes.HANDLE, wintypes.BOOL]
    k32.EndUpdateResourceW.restype = wintypes.BOOL

    h = k32.BeginUpdateResourceW(exe_path, False)
    if not h:
        raise SystemExit(
            "无法打开 exe 资源（错误码 %d）。请确认文件存在且没有正在运行。"
            % ctypes.get_last_error()
        )

    # 1) 每个尺寸一条 RT_ICON(3) 资源，ID 依次为 1..N
    group = struct.pack("<HHH", 0, 1, len(entries))
    for idx, (w, hh, bits, size, blob) in enumerate(entries, start=1):
        buf = ctypes.create_string_buffer(blob, len(blob))
        ok = k32.UpdateResourceW(
            h, ctypes.c_void_p(3), ctypes.c_void_p(idx), 1033,
            ctypes.cast(buf, ctypes.c_void_p), len(blob),
        )
        if not ok:
            k32.EndUpdateResourceW(h, True)
            raise SystemExit("写入图标资源失败（ID %d）：%d" % (idx, ctypes.get_last_error()))
        group += struct.pack("<BBBBHHIH", w, hh, 0, 0, 1, bits, size, idx)

    # 2) RT_GROUP_ICON(14) 资源，ID 为 res_id
    gbuf = ctypes.create_string_buffer(group, len(group))
    ok = k32.UpdateResourceW(
        h, ctypes.c_void_p(14), ctypes.c_void_p(res_id), 1033,
        ctypes.cast(gbuf, ctypes.c_void_p), len(group),
    )
    if not ok:
        k32.EndUpdateResourceW(h, True)
        raise SystemExit("写入图标组资源失败：%d" % ctypes.get_last_error())

    if not k32.EndUpdateResourceW(h, False):
        raise SystemExit("提交资源更新失败：%d" % ctypes.get_last_error())
    print("已注入图标资源: %s (%d 个尺寸, 资源 ID %d)" % (exe_path, len(entries), res_id))


def main():
    exe = os.path.join(ROOT, "dist", "review-guard.exe")
    ico = os.path.join(ROOT, "assets", "icon.ico")
    if len(sys.argv) > 1:
        exe = sys.argv[1]
    if len(sys.argv) > 2:
        ico = sys.argv[2]
    embed(exe, ico)


if __name__ == "__main__":
    main()
