#!/usr/bin/env bash
# 可重复执行的「原版 Web | SuperTool Lite」同尺寸并排对比环境。
#
# 用法：
#   ./run-side-by-side.sh start [端口] [标签]   # 准备隔离快照 + 启动原版 Web + 启动 Lite + 摆位
#   ./run-side-by-side.sh shot  [输出.png]       # 抓取当前屏幕并按窗口几何拼成左原版|右Lite
#   ./run-side-by-side.sh stop                  # 停止本脚本启动的 Web/Lite/Chrome
#
# 安全边界：
#   - 绝不写 ~/.supertool_dir 或 ~/.supertool/supertool.db（生产库只读都不读，快照来自隔离库新建）
#   - 原版 Web 使用独立 HOME=$SBS/orig-home 与独立端口（默认 14321，避开 14200/49152）
#   - Lite 使用独立 SUPERTOOL_LITE_DATA_DIR=$SBS/lite-data（与 ~/.supertool-lite 隔离）
#   - 不向局域网发任何广播/测试消息；Web 仅绑定 127.0.0.1

set -euo pipefail
ROOT="$(cd "$(dirname "$0")" && pwd)"
CMD="${1:-help}"
PORT="${2:-14321}"
TAG="${3:-p5layout}"
SBS="/tmp/sbs-$TAG"
ORIG_HOME="$SBS/orig-home"
LITE_DIR="$SBS/lite-data"
CHROME_PROFILE="$SBS/chrome-profile"
WEB_URL="http://127.0.0.1:$PORT/"

pid_file() { echo "$SBS/$1.pid"; }
kill_pid() {
  local f; f="$(pid_file "$1")"
  if [ -f "$f" ]; then
    local p; p="$(cat "$f")"
    if kill -0 "$p" 2>/dev/null; then kill "$p" 2>/dev/null || true; fi
    rm -f "$f"
  fi
}

prepare_data() {
  mkdir -p "$ORIG_HOME/.supertool" "$LITE_DIR" "$CHROME_PROFILE"
  echo "$ORIG_HOME/.supertool" > "$ORIG_HOME/.supertool_dir"
  printf 'isolated comparison snapshot\n' > "$LITE_DIR/.no-auto-bak"
  # 首次：由隔离 HOME 下的 stool serve 初始化一份干净的隔离库，避免暴露生产数据
  if [ ! -f "$ORIG_HOME/.supertool/supertool.db" ]; then
    HOME="$ORIG_HOME" /usr/local/bin/stool serve --host 127.0.0.1 --port "$PORT" > "$SBS/serve.log" 2>&1 &
    echo $! > "$(pid_file serve)"
    for _ in $(seq 1 80); do grep -q '初始密码:' "$SBS/serve.log" 2>/dev/null && break; sleep 0.2; done
    seed_demo_data
    stop_only
  fi
}

seed_demo_data() {
  local ADMIN_PW; ADMIN_PW="$(grep -oP '初始密码: \K\S+' "$SBS/serve.log" | head -1 || true)"
  [ -n "$ADMIN_PW" ] || { echo "未找到 bootstrap admin 密码，请看 $SBS/serve.log"; return 1; }
  local TOKEN=""
  for _ in $(seq 1 30); do
    TOKEN="$(curl -s -X POST "${WEB_URL}api/auth/login" -H 'Content-Type: application/json' \
      -d "{\"username\":\"admin\",\"password\":\"$ADMIN_PW\"}" | python3 -c 'import sys,json
try: print(json.load(sys.stdin)["data"]["token"])
except Exception: pass' || true)"
    [ -n "$TOKEN" ] && break
    sleep 0.3
  done
  [ -n "$TOKEN" ] || { echo "登录失败，请看 $SBS/serve.log"; return 1; }
  echo "$TOKEN" > "$SBS/admin-token"
  python3 - "$WEB_URL" "$TOKEN" <<'PY'
import json, sys, urllib.request
url, token = sys.argv[1], sys.argv[2]
def invoke(cmd, args):
    req = urllib.request.Request(url + 'api/invoke',
        data=json.dumps({'cmd': cmd, 'args': args}).encode(),
        headers={'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json'})
    with urllib.request.urlopen(req) as r: return json.loads(r.read())
todos = invoke('get_all_todos', {}).get('data') or []
if todos: invoke('delete_todos_many', {'ids': [t['id'] for t in todos]})
for t in [
 {'text':'每日巡检核心服务健康状态','priority':'high','dueDate':'2026-12-30','tag':'ops','repeatType':'daily','repeatInterval':1},
 {'text':'周末发布前全链路回归','priority':'medium','dueDate':'2026-12-31','tag':'release','repeatType':'weekly','repeatInterval':1},
 {'text':'整理服务器分组树','priority':'low','dueDate':'2027-01-05','tag':'ops'},
 {'text':'备份配置与密钥轮换复核','priority':'medium','dueDate':'2026-12-28','tag':'sec'},
]: invoke('add_todo', {'todo': t})
for gid, name, pid in [('g-prod','生产环境',None),('g-east','华东','g-prod'),('g-pay','支付','g-east'),('g-test','测试环境',None)]:
    invoke('add_server_group', {'group': {'id':gid,'name':name,'description':'','parentId':pid,'color':'#5fc8f5','createdAt':'2026-12-29T00:00:00Z','updatedAt':'2026-12-29T00:00:00Z'}})
for name, host, grp in [('支付网关-01','203.0.113.11','g-pay'),('应用服务-02','198.51.100.22','g-test')]:
    invoke('add_server', {'server': {'name':name,'host':host,'port':22,'username':'ops','authType':'key','sshKeyPath':'/tmp/demo_key','groupId':grp,'description':'演示服务器','tags':[],'requiresApproval':False}})
PY
}

sync_snapshot() {
  # 停止 Web 保证 WAL checkpoint，再把同一份隔离快照复制到 Lite 数据目录
  kill_pid serve
  sleep 0.4
  for f in "$ORIG_HOME/.supertool/supertool.db"*; do
    [ -f "$f" ] || continue
    cp "$f" "$LITE_DIR/$(basename "$f")"
  done
}

start_env() {
  mkdir -p "$SBS"
  echo "$SBS" > /tmp/sbs-active-path
  prepare_data
  sync_snapshot
  HOME="$ORIG_HOME" /usr/local/bin/stool serve --host 127.0.0.1 --port "$PORT" > "$SBS/serve.log" 2>&1 &
  echo $! > "$(pid_file serve)"
  for _ in $(seq 1 80); do curl -sf "$WEB_URL" >/dev/null && break; sleep 0.2; done
  sleep 0.4
  ADMIN_PW="$(grep -oP '初始密码: \K\S+' "$SBS/serve.log" | head -1 || true)"
  echo "[原版 Web] $WEB_URL  账号 admin / 密码 ${ADMIN_PW:-见 $SBS/serve.log}"
  echo "[Lite] 数据目录 $LITE_DIR"
  # 启动 Chrome（独立 profile，登录态持久）与 Lite
  google-chrome --no-first-run --no-default-browser-check \
    --user-data-dir="$CHROME_PROFILE" --window-size=960,980 --window-position=0,40 \
    --app="$WEB_URL" > "$SBS/chrome.log" 2>&1 &
  echo $! > "$(pid_file chrome)"
  sleep 1.2
  SUPERTOOL_LITE_DATA_DIR="$LITE_DIR" /usr/bin/supertool-lite > "$SBS/lite.log" 2>&1 &
  echo $! > "$(pid_file lite)"
  for _ in $(seq 1 60); do
    niri msg --json windows 2>/dev/null | grep -q 'SuperTool Lite (GPUI)' && break
    sleep 0.2
  done
  # 两个窗口等宽并排（niri 两列，每列 960px）
  local wid
  wid="$(niri msg --json windows | python3 -c 'import sys,json;[print(w["id"]) for w in json.load(sys.stdin) if w["title"]=="SuperTool Lite (GPUI)"]' | head -1 || true)"
  if [ -n "$wid" ]; then
    niri msg action focus-window --id "$wid" >/dev/null 2>&1 || true
    niri msg action set-window-width 960 >/dev/null 2>&1 || true
  fi
  echo "[完成] 左：原版 Web（127.0.0.1:$PORT）｜右：SuperTool Lite（同尺寸 960）"
  echo "[停止] $0 stop $PORT $TAG"
}

take_shot() {
  [ -f /tmp/sbs-active-path ] && SBS="$(cat /tmp/sbs-active-path)"
  local OUT="${1:-$ROOT/screenshots/p5-side-by-side.png}"
  mkdir -p "$(dirname "$OUT")"
  grim "$SBS/full.png"
  python3 - "$SBS/full.png" "$SBS/windows.json" <<'PY'
import json, subprocess, sys
data = json.loads(subprocess.check_output(['niri','msg','--json','windows']))
web = [w for w in data if '127.0.0.1' in w.get('title','') or 'SuperTool' in w.get('title','') and 'Lite' not in w.get('title','')]
lite = [w for w in data if w.get('title') == 'SuperTool Lite (GPUI)']
json.dump({'web': web[:1], 'lite': lite[:1]}, open(sys.argv[2],'w'))
PY
  # 使用 grim 全屏按窗口几何裁剪（niri 输出的 tile_size 为窗口尺寸）
  local WEB_ID LITE_ID
  WEB_ID="$(python3 -c 'import json;d=json.load(open("'"$SBS"'/windows.json"));print(d["web"][0]["id"] if d["web"] else "")')"
  LITE_ID="$(python3 -c 'import json;d=json.load(open("'"$SBS"'/windows.json"));print(d["lite"][0]["id"] if d["lite"] else "")')"
  if [ -n "$WEB_ID" ]; then grim -g "$(niri msg --json windows | python3 -c '
import sys,json
d=json.load(sys.stdin)
w=next((x for x in d if str(x["id"])=="'"$WEB_ID"'"),None)
if w:
    t=w["layout"]["tile_size"]; pos=w["layout"]["pos_in_scrolling_layout"]
    print(f"{int(pos[0])},{int(pos[1])} {int(t[0])}x{int(t[1])}")
')" "$SBS/web.png" 2>/dev/null || true; fi
  if [ -n "$LITE_ID" ]; then grim -g "$(niri msg --json windows | python3 -c '
import sys,json
d=json.load(sys.stdin)
w=next((x for x in d if str(x["id"])=="'"$LITE_ID"'"),None)
if w:
    t=w["layout"]["tile_size"]; pos=w["layout"]["pos_in_scrolling_layout"]
    print(f"{int(pos[0])},{int(pos[1])} {int(t[0])}x{int(t[1])}")
')" "$SBS/lite.png" 2>/dev/null || true; fi
  if [ -f "$SBS/web.png" ] && [ -f "$SBS/lite.png" ]; then
    convert "$SBS/web.png" -resize 960x980! "$SBS/web-s.png"
    convert "$SBS/lite.png" -resize 960x980! "$SBS/lite-s.png"
    convert "$SBS/web-s.png" "$SBS/lite-s.png" +append "$OUT"
  else
    cp "$SBS/full.png" "$OUT"
  fi
  echo "[截图] $OUT"
}

stop_only() {
  if [ -f /tmp/sbs-active-path ]; then SBS="$(cat /tmp/sbs-active-path)"; fi
  kill_pid lite
  kill_pid chrome
  kill_pid serve
}

case "$CMD" in
  start) start_env ;;
  shot)  take_shot "$PORT" ;;
  stop)  stop_only ;;
  *) sed -n '2,16p' "$0" ;;
esac
