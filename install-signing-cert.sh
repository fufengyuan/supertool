#!/bin/bash
# ─────────────────────────────────────────────────────────────────────────────
# 一次性安装本地自签代码签名证书（不需要 Apple 开发者账号）
#
# 为什么需要它：
#   adhoc 签名的身份是「二进制哈希」，每次重新打包都变，导致 macOS 的
#   「屏幕录制」「本地网络」授权记录永远对不上号——系统设置里看不到 App，
#   用户无从开启；即使开着，重新打包立刻失效。
#   自签证书的身份是「证书指纹 + 包名」，与构建无关，授权一次长期有效。
#
# 这个脚本做四件事：
#   1. 生成自签证书（openssl，10 年有效）
#   2. 导入到 ~/.supertool/SuperToolLocal.keychain-db（专用 keychain，不污染登录钥匙串）
#   3. 把它加进 keychain 搜索列表，并授予 codesign 使用权限
#   4. 加入信任（这一步在 macOS 上会要求输入一次登录密码）
#
# 幂等：重复运行不会重复生成证书，只会重做导入与信任。
# 证书文件保存在 ~/.supertool/signing/，**不要提交到 git**（含私钥）。
# ─────────────────────────────────────────────────────────────────────────────
set -euo pipefail

SIGN_IDENTITY="${SIGN_IDENTITY:-SuperTool Local Signing}"
BASE="${SUPERTOOL_SIGN_DIR:-$HOME/.supertool/signing}"
KEYCHAIN="${SIGN_KEYCHAIN:-$HOME/.supertool/SuperToolLocal.keychain-db}"
PASS_FILE="$HOME/.supertool/.signkeychain-pass"
LOGIN_KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"

step() { printf '\n\033[1m%s\033[0m\n' "$*"; }
ok()   { printf '  ✅ %s\n' "$*"; }
warn() { printf '  ⚠️  %s\n' "$*"; }
die()  { printf '\n❌ %s\n' "$*" >&2; exit 1; }

[ "$(uname)" = "Darwin" ] || die "此脚本仅用于 macOS"

mkdir -p "$BASE" "$(dirname "$KEYCHAIN")"

# ── 1. keychain 密码 ─────────────────────────────────────────────────────────
if [ ! -f "$PASS_FILE" ]; then
    step "1/5 生成 keychain 密码"
    openssl rand -base64 24 | tr -d '\n' > "$PASS_FILE"
    chmod 600 "$PASS_FILE"
    ok "写入 $PASS_FILE（chmod 600）"
else
    step "1/5 keychain 密码已存在"
    ok "$PASS_FILE"
fi
KC_PASS="$(cat "$PASS_FILE")"

# ── 2. 专用 keychain ─────────────────────────────────────────────────────────
step "2/5 准备专用 keychain"
if [ ! -f "$KEYCHAIN" ]; then
    security create-keychain -p "$KC_PASS" "$KEYCHAIN"
    ok "已创建 $KEYCHAIN"
else
    ok "已存在 $KEYCHAIN"
fi
security set-keychain-settings -lut 21600 "$KEYCHAIN"
security unlock-keychain -p "$KC_PASS" "$KEYCHAIN"
ok "已解锁"

# ── 3. 证书 ──────────────────────────────────────────────────────────────────
step "3/5 准备自签证书"
if [ -f "$BASE/cert.pem" ] && [ -f "$BASE/key.pem" ]; then
    ok "复用已有证书 $BASE/cert.pem"
else
    cat > "$BASE/cert.cnf" <<'EOF'
[req]
distinguished_name = dn
x509_extensions = v3
prompt = no
[dn]
CN = SuperTool Local Signing
[v3]
basicConstraints = critical,CA:false
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
EOF
    openssl req -x509 -newkey rsa:2048 -keyout "$BASE/key.pem" -out "$BASE/cert.pem" \
        -days 3650 -nodes -config "$BASE/cert.cnf" 2>/dev/null
    chmod 600 "$BASE/key.pem"
    ok "已生成证书（10 年有效）"
fi
chmod 600 "$BASE"/*.pem 2>/dev/null || true
openssl x509 -in "$BASE/cert.pem" -noout -subject -enddate | sed 's/^/     /'

# ── 4. 导入 keychain ─────────────────────────────────────────────────────────
step "4/5 导入 keychain 并授权 codesign"
# -legacy：macOS 上新版 openssl 产出的 PKCS12 默认算法 Security 框架不认
openssl pkcs12 -export -legacy \
    -inkey "$BASE/key.pem" -in "$BASE/cert.pem" \
    -out "$BASE/bundle.p12" -name "$SIGN_IDENTITY" -passout pass:supertool 2>/dev/null

if security find-identity -p codesigning "$KEYCHAIN" 2>/dev/null | grep -q "$SIGN_IDENTITY"; then
    ok "证书已在 keychain 中，跳过导入"
else
    security import "$BASE/bundle.p12" -k "$KEYCHAIN" -P supertool \
        -T /usr/bin/codesign -T /usr/bin/security >/dev/null
    ok "已导入"
fi
security set-key-partition-list -S apple-tool:,apple:,codesign: \
    -s -k "$KC_PASS" "$KEYCHAIN" >/dev/null 2>&1
ok "已允许 codesign 无交互使用该私钥"
rm -f "$BASE/bundle.p12"

# 加进搜索列表（保留已有的，避免顶掉 login keychain）
EXISTING="$(security list-keychains -d user | tr -d '"' | tr -s ' \n' ' ' | sed 's/^ *//;s/ *$//' | tr ' ' '\n' | grep -v '^$' | grep -v "$KEYCHAIN" || true)"
# shellcheck disable=SC2086
security list-keychains -d user -s "$KEYCHAIN" $EXISTING
ok "已加入 keychain 搜索列表"

# ── 5. 信任 ──────────────────────────────────────────────────────────────────
step "5/5 加入信任（可能需要输入一次登录密码）"
if security find-identity -v -p codesigning 2>/dev/null | grep -q "$SIGN_IDENTITY"; then
    ok "证书已受信任（valid identity）"
else
    echo "  需要授权把该证书标为可信根。若弹出对话框，请输入登录密码。"
    security add-trusted-cert -r trustRoot -k "$LOGIN_KEYCHAIN" "$BASE/cert.pem" \
        || die "加入信任失败。可手动在「钥匙串访问」里把 SuperTool Local Signing 设为始终信任"
fi

# ── 验证 ─────────────────────────────────────────────────────────────────────
step "验证"
IDENT_LINE="$(security find-identity -v -p codesigning 2>/dev/null | grep "$SIGN_IDENTITY" || true)"
if [ -z "$IDENT_LINE" ]; then
    die "仍查不到有效签名身份，请检查上面「加入信任」的结果"
fi
printf '  %s\n' "$IDENT_LINE"

TMPD="$(mktemp -d)"
trap 'rm -rf "$TMPD"' EXIT
cp /bin/echo "$TMPD/probe"
codesign --force --sign "$SIGN_IDENTITY" --keychain "$KEYCHAIN" "$TMPD/probe" >/dev/null 2>&1 \
    || die "试签失败"
REQ="$(codesign -d -r- "$TMPD/probe" 2>&1 | grep 'designated =>')"
if echo "$REQ" | grep -q "certificate leaf"; then
    ok "签名身份稳定（不是 cdhash）"
    printf '     %s\n' "$REQ"
else
    die "签名后身份仍是 cdhash，请检查证书信任设置"
fi

printf '\n\033[1m完成\033[0m\n'
echo "  以后 ./build.sh pkg 会自动用「$SIGN_IDENTITY」签名。"
echo "  证书文件在 $BASE —— 含私钥，不要提交到 git，也不要删（删了身份就变，需要重新授权）。"
