#!/usr/bin/env bash
# 以调试模式启动 Chrome/Chromium，供 CDP 连接。
# 用法：bash start-chrome-linux.sh [自定义用户目录]

PORT=9222
PROFILE="${1:-$HOME/.review-guard-chrome}"

CHROME_BIN=""
for c in google-chrome google-chrome-stable chromium chromium-browser; do
  if command -v "$c" >/dev/null 2>&1; then CHROME_BIN="$c"; break; fi
done

if [ -z "$CHROME_BIN" ]; then
  echo "未找到 Chrome/Chromium，请先安装。" >&2
  exit 1
fi

echo "调试端口: $PORT"
echo "用户目录: $PROFILE"
"$CHROME_BIN" --remote-debugging-port="$PORT" --user-data-dir="$PROFILE" \
  --no-first-run --no-default-browser-check >/dev/null 2>&1 &
echo "已启动。请手动登录审核系统并停留在任务页面。"
