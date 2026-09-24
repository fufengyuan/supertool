#!/bin/bash
# 公网隧道门控验证（带重试，容忍 trycloudflare 边缘间歇 530）
# 用法: ./verify_tunnel_gate.sh <https://xxx.trycloudflare.com>
set -u
URL="${1:?用法: $0 <公网URL>}"

# 带重试的请求：先等 /api/health 拿到 200，确保隧道边缘链路就绪
wait_ready() {
  for i in $(seq 1 20); do
    c=$(curl -s -o /dev/null -w "%{http_code}" --max-time 12 --noproxy '*' "$URL/api/health")
    [ "$c" = "200" ] && return 0
    sleep 5
  done
  return 1
}

# get <path> <额外参数...> → 输出 "HTTP码|响应体"
req() {
  local method="$1"; shift
  local path="$1"; shift
  for i in $(seq 1 8); do
    out=$(curl -s -o /tmp/_vb -w "%{http_code}" --max-time 15 --noproxy '*' \
      -X "$method" "$URL$path" "$@" 2>/dev/null)
    if [ "$out" != "530" ] && [ -n "$out" ]; then
      echo "$out|$(cat /tmp/_vb | tr -d '\n' | head -c 300)"
      return 0
    fi
    sleep 4
  done
  echo "530|(边缘持续不可达)"
}

echo "=== 公网 URL: $URL ==="
if ! wait_ready; then echo "!! 隧道边缘 20 次均未就绪"; fi
echo

echo "--- 1. 未配对 POST /api/invoke → 期望 401 code=unpaired ---"
req POST /api/invoke -H "Content-Type: application/json" -d '{}'
echo

echo "--- 2. 未配对 GET /api/remote/status → 期望 403 ---"
req GET /api/remote/status
echo

echo "--- 3. 未配对 GET /api/admin/users → 期望 401（门控先拦）---"
req GET /api/admin/users
echo

echo "--- 4. 未配对 GET /ws → 期望 401 ---"
req GET /ws
echo

echo "--- 5. 静态资源 / → 期望 200 ---"
req GET /
echo

echo "--- 6. 公网注册端点（已删除）→ 不应是 JSON success ---"
req POST /api/auth/register -H "Content-Type: application/json" -d '{"username":"hack","password":"123456"}'
echo

echo "--- 7. 配对后访问 /api/invoke → 期望 401「未登录」（门控放行、JWT 拦截）---"
TOK=$(curl -s --noproxy '*' -X POST http://127.0.0.1:14200/api/remote/pair \
  -H "Content-Type: application/json" -d '{}' \
  | /usr/bin/python3 -c 'import sys,json;print(json.load(sys.stdin)["data"]["token"])' 2>/dev/null)
echo "令牌: ${TOK:0:12}..."
if [ -n "$TOK" ]; then
  # /pair/accept 换设备 Cookie（跟随重定向）
  for i in $(seq 1 8); do
    c=$(curl -s -L -c /tmp/_v7.jar -o /dev/null -w "%{http_code}" --max-time 15 --noproxy '*' "$URL/pair/accept?t=$TOK")
    [ "$c" != "530" ] && break; sleep 4
  done
  echo "accept HTTP=$c, 设备 Cookie:"
  grep -i supertool_remote_device /tmp/_v7.jar | awk '{print "  "$6" = "${7:0:16}"..."}'
  echo "配对前（无 Cookie）:"
  req POST /api/invoke -H "Content-Type: application/json" -d '{}'
  echo "配对后（带设备 Cookie）:"
  for i in $(seq 1 8); do
    out=$(curl -s -b /tmp/_v7.jar -o /tmp/_vb -w "%{http_code}" --max-time 15 --noproxy '*' \
      -X POST "$URL/api/invoke" -H "Content-Type: application/json" -d '{}')
    [ "$out" != "530" ] && [ -n "$out" ] && break; sleep 4
  done
  echo "$out|$(cat /tmp/_vb | tr -d '\n' | head -c 300)"
else
  echo "取令牌失败"
fi

echo
echo "=== 第四步：本机回归（应保持免配对）==="
curl -s --noproxy '*' -o /dev/null -w "本机 /api/remote/status → %{http_code}（期望 200）\n" http://127.0.0.1:14200/api/remote/status
curl -s --noproxy '*' -o /dev/null -w "本机 /api/health        → %{http_code}（期望 200）\n" http://127.0.0.1:14200/api/health
curl -s --noproxy '*' -o /dev/null -w "本机 /api/invoke        → %{http_code}（期望 401 未登录，说明门控放行到 JWT）\n" \
  -X POST -H "Content-Type: application/json" -d '{}' http://127.0.0.1:14200/api/invoke
curl -s --noproxy '*' -o /dev/null -w "本机 /api/admin/users   → %{http_code}（期望 401 未登录，门控放行后 JWT 拦）\n" \
  http://127.0.0.1:14200/api/admin/users
echo
echo "=== 附加：本机伪造 CF 头（非隧道来源）→ 应仍按本机处理 ==="
curl -s --noproxy '*' -o /dev/null -w "本机 + 伪造 CF-Ray 访问 /api/remote/status → %{http_code}（本机直连且无隧道，仍 200）\n" \
  -H "CF-Ray: forged-SJC" http://127.0.0.1:14200/api/remote/status