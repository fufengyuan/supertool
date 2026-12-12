#!/bin/bash
set -e

MODE="${1:-pre-build}"
ARCH="${2:-native}"

# ─── 版本（从 package.json 自动读取）───
VERSION=$(grep '"version"' "$(dirname "$0")/package.json" | sed -E 's/.*"version": *"([^"]+)".*/\1/')
if [[ -z "$VERSION" ]]; then
    echo "❌ 无法从 package.json 读取版本号"
    exit 1
fi
echo "📦 版本: $VERSION"
PKG_OUTPUT="target/release"

# ─── RustDesk 引擎的 C 依赖（libyuv/libvpx/aom/opus/libvmaf）───
#
# SuperTool 现在把 RustDesk 编进来做局域网远程控制，它的 scrap crate 需要这些库。
# 走自建 shim 而不是完整 vcpkg：本机无 cmake，vcpkg bootstrap 装不动；
# Homebrew 也已移除 libyuv。
#
# shim 产物约 10MB 静态库，不进版本控制，首次构建要先跑一次：
#   ./third_party/rustdesk/scripts/build-vcpkg-shim.sh --prefix vcpkg-shim
# 之后 VCPKG_ROOT 指向它即可（这里的默认值就是这个位置）。
if [[ -z "${VCPKG_ROOT:-}" ]]; then
    if [[ -d "$(dirname "$0")/vcpkg-shim/installed/arm64-osx/lib" ]]; then
        export VCPKG_ROOT="$(cd "$(dirname "$0")" && pwd)/vcpkg-shim"
        echo "🔧 VCPKG_ROOT=$VCPKG_ROOT（RustDesk C 依赖 shim）"
    else
        echo "❌ 找不到 RustDesk 的 C 依赖 shim: vcpkg-shim/installed/arm64-osx/lib"
        echo "   先跑一次：./third_party/rustdesk/scripts/build-vcpkg-shim.sh --prefix vcpkg-shim"
        echo "   （或显式设 VCPKG_ROOT 指向已有的 shim）"
        exit 1
    fi
else
    echo "🔧 VCPKG_ROOT=$VCPKG_ROOT（外部指定）"
fi

# ═══════════════════════════════════════════
# CLI 编译（跨平台）
# ═══════════════════════════════════════════
build_cli() {
    local arch="$1"
    local target
    local os
    os="$(uname)"

    echo "🔨 Building CLI (stool)..."
    cd cli

    case "$arch" in
      arm64|aarch64)
        case "$os" in
          Darwin)  target="aarch64-apple-darwin" ;;
          Linux)   target="aarch64-unknown-linux-gnu" ;;
          *)       target="" ;;
        esac
        ;;
      x64|x86_64)
        case "$os" in
          Darwin)  target="x86_64-apple-darwin" ;;
          Linux)   target="x86_64-unknown-linux-gnu" ;;
          MINGW*|MSYS*|CYGWIN*|Windows_NT) target="x86_64-pc-windows-msvc" ;;
        esac
        ;;
      native)
        target=""
        ;;
      all)
        # macOS universal
        if [[ "$os" == "Darwin" ]]; then
            cargo build --release --target aarch64-apple-darwin
            cargo build --release --target x86_64-apple-darwin
            mkdir -p ../target/release
            lipo -create -output ../target/release/stool \
              target/aarch64-apple-darwin/release/stool \
              target/x86_64-apple-darwin/release/stool
            cd ..
            echo "✅ CLI universal built → target/release/stool"
            return
        fi
        target=""
        ;;
    esac

    # 注意：这是 cargo **workspace**，产物统一输出到 workspace 根的 target/，
    # 而不是 cli/target/（本函数开头 cd 进了 cli）。路径必须带 ../ 回到根。
    if [ -n "$target" ]; then
        cargo build --release --target "$target"
        SRC_DIR="../target/${target}/release"
    else
        cargo build --release
        SRC_DIR="../target/release"
    fi

    # 复制到 workspace 根的 target/release —— tauri.conf.json 的 resources
    # （"../target/release/stool"）正是从这里把 CLI 打进 app bundle。
    #
    # 旧实现用 `for dir in target/release target/*/release; do ... break; done`
    # 遍历猜测，但那两个路径都在 cli/ 下、根本不存在，所以**从未成功复制过**；
    # 再加上 `2>/dev/null || true` 把错误吞掉，于是根 target/release/stool
    # 一直是某次手工 native(arm64) 构建的残留 —— 无论打 x64 还是 arm64 包，
    # 装进去的都是那个陈旧的 arm64 CLI。
    DEST_DIR="../target/release"
    mkdir -p "$DEST_DIR"

    # native 构建时源就是目标，无需复制（否则会 cp 到自己）
    if [ "$SRC_DIR" != "$DEST_DIR" ]; then
        rm -f "$DEST_DIR/stool" "$DEST_DIR/stool.exe"
        if [ -f "$SRC_DIR/stool" ]; then
            cp -f "$SRC_DIR/stool" "$DEST_DIR/stool"
        elif [ -f "$SRC_DIR/stool.exe" ]; then
            cp -f "$SRC_DIR/stool.exe" "$DEST_DIR/stool.exe"
        else
            echo "❌ 未找到 CLI 产物: $SRC_DIR/stool（构建目标 ${target:-native}）"
            exit 1
        fi
    fi

    # 架构校验：防止再出现「x64 包里装 arm64 CLI」。
    # （universal 的 lipo 产物含多架构，arch=all 时已提前 return，这里只校验单架构）
    if [ "$(uname)" = "Darwin" ] && [ -f "$DEST_DIR/stool" ]; then
        # 用 bash 原生 case 模式匹配判断架构，不依赖 grep 的 ERE/BRE alternation
        # （某些精简版 grep 不支持 `a\|b`，会静默失配导致校验形同虚设）
        local file_out file_arch="" expected=""
        file_out=$(file -b "$DEST_DIR/stool" 2>/dev/null || echo "")
        case "$file_out" in
            *x86_64*) file_arch="x86_64" ;;
            *arm64*)  file_arch="arm64" ;;
        esac
        case "$arch" in
            x64|x86_64) expected="x86_64" ;;
            arm64|aarch64) expected="arm64" ;;
        esac
        if [ -n "$expected" ] && [ "$file_arch" != "$expected" ]; then
            echo "❌ CLI 架构不符：期望 [$expected]，实际 [${file_arch:-未知}]"
            echo "   源文件: $SRC_DIR/stool"
            exit 1
        fi
        if [ -n "$expected" ]; then
            echo "✅ CLI 架构校验通过: [$file_arch]"
        fi
    fi

    cd ..
    echo "✅ CLI built → target/release/"
}

# ─── macOS: 定位已构建的 .app（兼容 native 与 --target 交叉编译的产物目录）───
locate_macos_app() {
    local arch="${1:-native}"
    local target_triple=""
    case "$arch" in
        x64|x86_64) target_triple="x86_64-apple-darwin" ;;
        arm64|aarch64) target_triple="aarch64-apple-darwin" ;;
    esac
    local search="target/release/bundle/macos/*.app target/release/bundle/osx/*.app"
    if [ -n "$target_triple" ]; then
        search="target/${target_triple}/release/bundle/macos/*.app $search"
    fi
    local d
    for d in $search; do
        if [ -d "$d" ]; then echo "$d"; return 0; fi
    done
    return 1
}

# ─── 交付物版本一致性校验（2026-12-11 事故后加）───
# 事故：交叉编译 arm64 时 pkg 误选了 target/release/bundle/macos/ 下上一次 native 构建的
# 旧 .app，打出「文件名 7.111.1、内容 7.110.7」的包，用户装完版本号和许可证都是旧的。
# 这里在选中 .app 后核对 Info.plist 短版本号必须等于 package.json 的 VERSION，
# 不符立即失败，绝不再交付名实不符的包。
verify_app_version() {
    local app="$1"
    local plist="${app}/Contents/Info.plist"
    if [ ! -f "$plist" ]; then
        echo "❌ 版本校验失败：找不到 $plist"; return 1
    fi
    local built
    built=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist" 2>/dev/null || echo "")
    if [ "$built" != "$VERSION" ]; then
        echo "❌ 版本校验失败：选中的 .app 是 $built，但本次要打的是 $VERSION"
        echo "   app: $app"
        echo "   这通常意味着选中了旧构建产物（交叉编译时 target/release/bundle/ 下的残留）。"
        echo "   请确认 tauri build 用的是 --target 对应目录，且没有被 fallback 到 native 产物。"
        return 1
    fi
    echo "✅ 版本校验通过：.app = $built = VERSION $VERSION"
    return 0
}

# ─── macOS: 本地自签证书身份（比 adhoc 稳定）───
#
# 为什么从 adhoc 换成自签证书（2026-12-09 实测）：
# adhoc 签名的 designated requirement 是 `cdhash H"..."`，**每次重新打包 CDHash 都变**。
# 后果是系统里的「屏幕录制 / 本地网络」授权记录指向一个已经不存在的旧构建：
#   - 系统设置列表里看不到 App → 用户无从开启
#   - 就算勾上了，重新打包立刻失效
# 换成自签证书后，designated requirement 变成：
#   identifier "com.fufengyuan.supertool.tauri" and certificate leaf = H"<证书指纹>"
# 这个组合与构建无关，重新打包签名身份**完全不变**，授权一次长期有效。
#
# 不需要 Apple 开发者账号：证书由 openssl 本机生成，导入专用 keychain 即可。
# 唯一手工步骤是本机信任该证书（zsh install-signing-cert.sh 会做）。
SIGN_IDENTITY="SuperTool Local Signing"
SIGN_KEYCHAIN="$HOME/.supertool/SuperToolLocal.keychain-db"
SIGN_KEYCHAIN_PASS_FILE="$HOME/.supertool/.signkeychain-pass"

# 解锁专用 keychain。密码存在 ~/.supertool/.signkeychain-pass（chmod 600）。
unlock_sign_keychain() {
    [ -f "$SIGN_KEYCHAIN" ] || return 1
    [ -f "$SIGN_KEYCHAIN_PASS_FILE" ] || return 1
    local pass
    pass="$(cat "$SIGN_KEYCHAIN_PASS_FILE")"
    security unlock-keychain -p "$pass" "$SIGN_KEYCHAIN" >/dev/null 2>&1 || return 1
    return 0
}

# 自签证书可用吗：必须能查到 identity，且已在用户 keychain 搜索列表里。
have_sign_identity() {
    [ -f "$SIGN_KEYCHAIN" ] || return 1
    unlock_sign_keychain || return 1
    security find-identity -p codesigning "$SIGN_KEYCHAIN" 2>/dev/null \
        | grep -q "$SIGN_IDENTITY" || return 1
    return 0
}

# ─── macOS: 用自签证书签 .app（首选）───
#
# 与 resign_adhoc 的区别只在证书：都带同一份 entitlements。
# 签名后校验 designated requirement 里出现 `certificate leaf`——那才说明身份稳定。
# 若仍是 cdhash，说明证书没生效，直接失败，不要静默出一个会失效的包。
sign_macos_app() {
    local app="$1"
    local ent="${2:-tauri/SuperTool.entitlements}"
    [ -d "$app" ] || return 0

    local -a extra=()
    if [ -f "$ent" ]; then
        extra=(--entitlements "$ent")
    else
        echo "⚠️ 未找到 entitlements: $ent（签名后可能缺网络权限）"
    fi

    if ! codesign --force --deep \
            --sign "$SIGN_IDENTITY" --keychain "$SIGN_KEYCHAIN" \
            "${extra[@]}" "$app" 2>/dev/null; then
        echo "❌ 自签证书签名失败: $app"
        return 1
    fi

    local req
    req="$(codesign -d -r- "$app" 2>&1 | grep 'designated =>')"
    if ! echo "$req" | grep -q "certificate leaf"; then
        echo "❌ 签名后 designated requirement 仍不是证书身份，权限会随打包失效"
        echo "   实际: ${req:-（读不到）}"
        return 1
    fi

    echo "✅ 自签证书签名完成（身份稳定）: $(echo "$req" | sed 's/.*designated => //')"
    return 0
}

# ─── macOS: 统一入口，优先自签证书，缺失才回退 adhoc ───
sign_macos_bundle() {
    local app="$1"
    local ent="${2:-tauri/SuperTool.entitlements}"
    if have_sign_identity; then
        sign_macos_app "$app" "$ent" && return 0
        echo "⚠️ 自签证书签名失败，回退 adhoc（授权会随打包失效）"
    else
        echo "⚠️ 未找到自签证书「$SIGN_IDENTITY」，回退 adhoc"
        echo "   一次性修复：./install-signing-cert.sh"
    fi
    resign_adhoc "$app" "$ent"
}

# ─── macOS: 把 Tauri 产出的 .app 重签成有效 adhoc 签名 ───
#
# 为什么必须重签（2026-12-09 实测）：
# Tauri/linker 产出的 bundle 带的是 **linker-signed** 临时签名
# （`flags=0x20002(adhoc,linker-signed)`）。这种签名只是链接器顺手打的时间戳，
# 没有真正的 CodeDirectory 主哈希，**macOS 不把它当作可信任签名**。
# 后果是「本地网络」隐私权限永远不会按这个 App 记账，于是：
#   - UDP 广播 / 组播 / 局域网单播全部失败：`No route to host (os error 65)`
#   - 读网卡 MAC 被脱敏成占位值 `02:00:00:00:00:00`
#   - 局域网发现彻底失效（设备全离线），且错误只 emit 到前端，不落盘
# 用 `codesign --force --sign -` 重新签成 `flags=0x2(adhoc)` 后，同一份二进制
# 从 Finder 启动立刻能发广播（实测 5/5 成功，重启 3 次稳定）。
#
# 必须带 --entitlements：不带的裸重签会丢掉 network.client/server/multicast。
resign_adhoc() {
    local app="$1"
    local ent="${2:-tauri/SuperTool.entitlements}"
    [ -d "$app" ] || return 0

    local before
    before=$(codesign -dv --verbose=2 "$app" 2>&1 | grep -oE 'flags=0x[0-9a-f]+[^ ]*' | head -1)

    local -a extra=()
    if [ -f "$ent" ]; then
        extra=(--entitlements "$ent")
    else
        echo "⚠️ 未找到 entitlements: $ent（重签后可能缺网络权限）"
    fi

    if ! codesign --force --sign - "${extra[@]}" "$app" 2>/dev/null; then
        echo "❌ 重签失败: $app"
        return 1
    fi

    local after
    after=$(codesign -dv --verbose=2 "$app" 2>&1 | grep -oE 'flags=0x[0-9a-f]+[^ ]*' | head -1)
    if echo "$after" | grep -q "linker-signed"; then
        echo "⚠️ 重签后仍是 linker-signed: $app（本地网络权限可能仍失效）"
        return 1
    fi
    echo "✅ 重签为 adhoc 有效签名: ${before:-?} → ${after:-?}"
}

# ─── macOS: 用 hdiutil 自建 dmg（含 .app + /Applications 软链，可拖拽安装）───
# 不走 Tauri 的 bundle_dmg.sh —— 它依赖一段 Finder 美化 AppleScript，
# 在无 GUI 会话 / 慢 Finder 的环境下会 AppleEvent 超时(-1712)导致整个打包失败。
# hdiutil 无此依赖，产物是功能完整的安装 dmg（仅少了卷图标等外观）。
make_macos_dmg() {
    local app_path="$1"
    local out_dmg="$2"
    local volname="${3:-SuperTool}"
    if [ ! -d "$app_path" ]; then
        echo "❌ 找不到 app bundle: $app_path"
        return 1
    fi
    local stage
    stage="$(mktemp -d)"
    cp -R "$app_path" "$stage/"
    ln -s /Applications "$stage/Applications"
    rm -f "$out_dmg"
    echo "📦 生成 dmg (hdiutil，跳过 Finder 美化)..."
    if ! hdiutil create -volname "$volname" -srcfolder "$stage" -ov -format UDZO "$out_dmg"; then
        echo "❌ hdiutil 生成 dmg 失败"
        rm -rf "$stage"
        return 1
    fi
    rm -rf "$stage"
    echo "✅ dmg → $out_dmg"
}

# ─── 通用：Tauri 构建 ───
tauri_build() {
    local arch="${1:-native}"
    echo "🔨 Building Tauri app... (arch: $arch)"
    local os
    os="$(uname)"

    # 根据 arch 确定 Rust 编译目标 triple
    local target_flag=""
    if [ "$arch" != "native" ] && [ "$arch" != "all" ]; then
        case "$os" in
            Darwin)
                if [ "$arch" = "x64" ] || [ "$arch" = "x86_64" ]; then
                    target_flag="--target x86_64-apple-darwin"
                elif [ "$arch" = "arm64" ] || [ "$arch" = "aarch64" ]; then
                    target_flag="--target aarch64-apple-darwin"
                fi
                ;;
            Linux)
                if [ "$arch" = "x64" ] || [ "$arch" = "x86_64" ]; then
                    target_flag="--target x86_64-unknown-linux-gnu"
                elif [ "$arch" = "arm64" ] || [ "$arch" = "aarch64" ]; then
                    target_flag="--target aarch64-unknown-linux-gnu"
                fi
                ;;
        esac
    fi

    case "$os" in
        Darwin)
            # macOS: 只出 .app；dmg 由 make_macos_dmg（hdiutil）单独生成，
            # 避免 Tauri 的 bundle_dmg.sh 依赖 Finder 美化 AppleScript 超时导致打包失败
            # shellcheck disable=SC2086
            pnpm tauri build --bundles app $target_flag || pnpm tauri build --bundles app $target_flag
            # 关键：把 linker-signed 重签成有效 adhoc，否则本地网络权限不生效
            local built_app
            built_app="$(locate_macos_app "$arch")" && sign_macos_bundle "$built_app"
            ;;
        Linux)
            # Linux: deb + rpm
            # shellcheck disable=SC2086
            pnpm tauri build --bundles deb,rpm $target_flag || pnpm tauri build --bundles deb,rpm $target_flag
            ;;
        *)
            pnpm tauri build
            ;;
    esac
    echo "✅ Tauri build complete"
}

# ═══════════════════════════════════════════
# macOS: 生成 .dmg (原生) + .pkg (增强)
# ═══════════════════════════════════════════
build_macos_all() {
    local arch="$1"
    build_cli "$arch"
    tauri_build "$arch"

    # FIX 2026-12-11: 下方 pkg 打包用 target_flag 决定去哪个 bundle 目录找 .app。
    # 此前这里从未定义 target_flag，导致 `if [ -n "$target_flag" ]` 恒为假，
    # pkg 永远选中 target/release/bundle/macos/ 下的旧 app（交叉编译时那是上一次 native
    # 构建的残留），打进旧二进制与新文件名不符的包。与 tauri_build 保持同一判据。
    local target_flag=""
    if [ "$arch" != "native" ] && [ "$arch" != "all" ]; then
        if [ "$arch" = "x64" ] || [ "$arch" = "x86_64" ]; then
            target_flag="--target x86_64-apple-darwin"
        elif [ "$arch" = "arm64" ] || [ "$arch" = "aarch64" ]; then
            target_flag="--target aarch64-apple-darwin"
        fi
    fi

    mkdir -p "$PKG_OUTPUT"

    # 清理上次打包残留的临时 DMG 文件（rw.*.dmg 是 create-dmg 的临时文件）
    rm -f target/release/bundle/macos/rw.*.dmg

    local arch_label=""
    if [ "$1" = "x64" ] || [ "$1" = "x86_64" ]; then
        arch_label="-x64"
    elif [ "$1" = "arm64" ] || [ "$1" = "aarch64" ]; then
        arch_label="-arm64"
    fi

    # ── 1. 生成 .dmg（hdiutil 自建，不依赖 Tauri 的 bundle_dmg.sh / Finder 美化）──
    local DMG_APP
    DMG_APP="$(locate_macos_app "$arch")" || DMG_APP=""
    if [ -n "$DMG_APP" ]; then
        local dmg_name="SuperTool-${VERSION}${arch_label}.dmg"
        make_macos_dmg "$DMG_APP" "$PKG_OUTPUT/$dmg_name" "SuperTool"
    else
        echo "❌ 找不到 .app，无法生成 dmg"
    fi

    # ── 2. 生成增强 .pkg（CLI + Skills 通过 postinstall 从 app bundle 分发）──
    local APP_PATH=""
    # Tauri 2.x: with --target, bundle goes to target/<triple>/release/bundle/
    local bundle_search_paths="target/release/bundle/macos/*.app target/release/bundle/osx/*.app"
    # 检查 target 特定路径
    if [ -n "$target_flag" ]; then
        local target_triple=""
        case "$arch" in
            x64|x86_64) target_triple="x86_64-apple-darwin" ;;
            arm64|aarch64) target_triple="aarch64-apple-darwin" ;;
        esac
        if [ -n "$target_triple" ]; then
            bundle_search_paths="target/${target_triple}/release/bundle/macos/*.app ${bundle_search_paths}"
        fi
    fi
    for d in $bundle_search_paths; do
        if [ -d "$d" ]; then APP_PATH="$d"; break; fi
    done
    if [ -z "$APP_PATH" ]; then
        echo "❌ .app bundle not found"; return
    fi
    echo "📱 Found app: $APP_PATH"
    verify_app_version "$APP_PATH" || return

    # 最终交付物校验：app bundle 内嵌的 CLI 必须与目标架构一致。
    # tauri.conf.json 的 resources 把 ../target/release/stool 打进
    # Contents/Resources/_up_/target/release/stool，postinstall 再从这里
    # 装到 /usr/local/bin。若这里架构错了，用户装完就是错的 CLI。
    local embedded_cli="${APP_PATH}/Contents/Resources/_up_/target/release/stool"
    if [ -f "$embedded_cli" ]; then
        local cli_out cli_arch="" want_arch=""
        cli_out=$(file -b "$embedded_cli" 2>/dev/null || echo "")
        case "$cli_out" in
            *x86_64*) cli_arch="x86_64" ;;
            *arm64*)  cli_arch="arm64" ;;
        esac
        case "$arch" in
            x64|x86_64) want_arch="x86_64" ;;
            arm64|aarch64) want_arch="arm64" ;;
        esac
        if [ -n "$want_arch" ] && [ "$cli_arch" != "$want_arch" ]; then
            echo "❌ app 内置 CLI 架构不符：期望 [$want_arch]，实际 [${cli_arch:-未知}]"
            echo "   路径: $embedded_cli"
            echo "   提示：先跑 ./build.sh pre-build $arch 重建 CLI，再打包"
            exit 1
        fi
        if [ -n "$want_arch" ]; then
            echo "✅ app 内置 CLI 架构校验通过: [$cli_arch]"
        fi
    else
        echo "⚠️ app 内未找到内置 CLI: $embedded_cli（pkg 安装时会跳过 CLI 分发）"
    fi

    local PKG_DIR="pkg-build"
    rm -rf "$PKG_DIR"
    mkdir -p "$PKG_DIR/scripts"

    # macOS 26.4.1+: pkgbuild --component 有 bug，bundle 路径会相对 CWD 解析
    # 导致 app 被装到 build 目录而非 /Applications。改用 --root 更可靠。
    cat > "$PKG_DIR/scripts/postinstall" << 'POSTINSTALL'
#!/bin/bash
set -e
# postinstall 参数: $1=包路径, $2=目标卷("/"), $3=安装位置("/" for --root)
# 硬编码路径，因为一定安装到 /Applications
# 安装位置推导：优先 $3（pkg 安装目标根），兜底 /Applications（兼容默认安装）
APP_DIR="${3:-/}/Applications/SuperTool.app"
[ -d "$APP_DIR" ] || APP_DIR="/Applications/SuperTool.app"
echo "🔧 SuperTool postinstall... (APP_DIR=$APP_DIR)"

CLI_SRC="${APP_DIR}/Contents/Resources/_up_/target/release/stool"
if [ -f "$CLI_SRC" ]; then
    mkdir -p /usr/local/bin
    if ! cp -f "$CLI_SRC" /usr/local/bin/stool; then
        echo "❌ 复制 stool 到 /usr/local/bin 失败（请检查权限/空间）" >&2
        exit 1
    fi
    chmod 755 /usr/local/bin/stool
    CLI_VER=$(/usr/local/bin/stool version 2>/dev/null | grep -o 'v[0-9.]*' | head -1 || echo "?")
    echo "✅ stool → /usr/local/bin/stool (${CLI_VER:-?})"
else
    # 不因 CLI 缺失让整个 pkg 安装失败（app 已装好，用户可用 GUI；CLI 可由 App 启动检测补装）
    echo "⚠️ 未找到 app 内置 CLI: ${CLI_SRC}（App 启动时会检测并提示一键安装）" >&2
fi

SKILLS_SRC="${APP_DIR}/Contents/Resources/_up_/skills"
if [ -d "$SKILLS_SRC" ]; then
    mkdir -p /usr/local/share/supertool/skills
    cp -R "$SKILLS_SRC"/* /usr/local/share/supertool/skills/ 2>/dev/null || true
    echo "✅ skills → /usr/local/share/supertool/skills"
else
    echo "⚠️ 未找到内置 skills 目录，跳过技能分发" >&2
fi

LOGGED_IN_USER=$(stat -f '%Su' /dev/console 2>/dev/null || echo "")
if [ -n "$LOGGED_IN_USER" ] && [ "$LOGGED_IN_USER" != "root" ]; then
    USER_HOME=$(dscl . -read "/Users/${LOGGED_IN_USER}" NFSHomeDirectory 2>/dev/null | cut -d' ' -f2 || echo "/Users/${LOGGED_IN_USER}")
    if [ -n "$USER_HOME" ] && [ -d "$USER_HOME" ]; then
        # ~/.supertool/skills symlink
        DATA_DIR="${USER_HOME}/.supertool"
        mkdir -p "${DATA_DIR}"
        chown "${LOGGED_IN_USER}" "${DATA_DIR}"
        USER_SKILLS="${DATA_DIR}/skills"
        if [ ! -e "$USER_SKILLS" ]; then
            ln -sf /usr/local/share/supertool/skills "$USER_SKILLS"
            chown -h "${LOGGED_IN_USER}" "$USER_SKILLS"
            echo "✅ Symlink: ${USER_SKILLS} -> /usr/local/share/supertool/skills"
        fi

        # 分发 skills 到各编程工具的用户级技能目录（统一 ~/.X/skills 结构）
        # Hermes / QClaw / Trae(国内+国际) / WorkBuddy / Reasonix / Claude Code / Codex / zcode 等（~/.agents）
        for SKILL_TARGET in "${USER_HOME}/.hermes/skills" \
                            "${USER_HOME}/.qclaw/skills" \
                            "${USER_HOME}/.trae-cn/skills" \
                            "${USER_HOME}/.trae/skills" \
                            "${USER_HOME}/.workbuddy/skills" \
                            "${USER_HOME}/.reasonix/skills" \
                            "${USER_HOME}/.claude/skills" \
                            "${USER_HOME}/.codex/skills" \
                            "${USER_HOME}/.agents/skills"; do
            if [ -d "$SKILLS_SRC" ]; then
                mkdir -p "${SKILL_TARGET}"
                for skill_dir in "$SKILLS_SRC"/*/; do
                    [ -d "$skill_dir" ] || continue
                    skill_name=$(basename "$skill_dir")
                    [ -n "$skill_name" ] || continue
                    skill_file="${skill_dir}SKILL.md"
                    [ -f "$skill_file" ] || continue
                    target_dir="${SKILL_TARGET}/${skill_name}"
                    mkdir -p "${target_dir}"
                    cp -f "$skill_file" "${target_dir}/SKILL.md"
                done
                chown -R "${LOGGED_IN_USER}" "${SKILL_TARGET}" 2>/dev/null || true
                echo "✅ skills → ${SKILL_TARGET}"
            fi
        done

    fi
fi
echo "✅ SuperTool installation complete!"
exit 0
POSTINSTALL
    chmod 755 "$PKG_DIR/scripts/postinstall"
    
    # 创建 component plist：禁止 macOS 26 上 pkgbuild 的自动 bundle relocate
    # 用 --component-plist 显式传递，防止 pkgbuild 忽略
    cat > "$PKG_DIR/component.plist" << 'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
    <dict>
        <key>BundleIsRelocatable</key>
        <false/>
        <key>BundleIsVersionChecked</key>
        <true/>
        <key>RootRelativeBundlePath</key>
        <string>Applications/SuperTool.app</string>
    </dict>
</array>
</plist>
PLIST

    # macOS 26.4.1+: pkgbuild --component 的 bundle 路径解析有问题
    # 会相对 CWD 安装到 build 目录。改用 --root 显式指定目录结构。
    rm -rf "$PKG_DIR/root"
    mkdir -p "$PKG_DIR/root/Applications"
    cp -Rf "$APP_PATH" "$PKG_DIR/root/Applications/SuperTool.app"
    pkgbuild --root "$PKG_DIR/root" \
        --component-plist "$PKG_DIR/component.plist" \
        --identifier "com.fufengyuan.supertool" \
        --version "$VERSION" \
        --install-location "/" \
        --scripts "$PKG_DIR/scripts" \
        "$PKG_OUTPUT/SuperTool-${VERSION}${arch_label}.pkg"

    rm -rf "$PKG_DIR"
    echo "✅ pkg → $PKG_OUTPUT/SuperTool-${VERSION}${arch_label}.pkg"
}

# ═══════════════════════════════════════════
# Linux: 生成 .AppImage (原生) + .deb (增强)
# ═══════════════════════════════════════════
build_linux_all() {
    local arch="$1"
    build_cli "$arch"
    tauri_build "$arch"

    mkdir -p "$PKG_OUTPUT"

    # ── 生成增强 .deb ──
    local TAURI_DEB=""
    for d in target/release/bundle/deb/*.deb target/release/bundle/app/*.deb; do
        if [ -f "$d" ]; then TAURI_DEB="$d"; break; fi
    done

    if [ -n "$TAURI_DEB" ]; then
        local DEB_DIR="deb-build"
        rm -rf "$DEB_DIR"
        mkdir -p "$DEB_DIR"
        dpkg-deb -R "$TAURI_DEB" "$DEB_DIR/root"

        mkdir -p "$DEB_DIR/root/usr/local/bin"
        cp -f target/release/stool "$DEB_DIR/root/usr/local/bin/"
        chmod 755 "$DEB_DIR/root/usr/local/bin/stool"

        mkdir -p "$DEB_DIR/root/usr/local/share/supertool/skills"
        if [ -d "skills" ]; then
            cp -R skills/* "$DEB_DIR/root/usr/local/share/supertool/skills/" 2>/dev/null || true
        fi

        cat > "$DEB_DIR/root/DEBIAN/postinst" << 'POSTINST'
#!/bin/bash
set -e
chmod 755 /usr/local/bin/stool 2>/dev/null || true
LOGGED_IN_USER=$(logname 2>/dev/null || echo "${SUDO_USER:-}")
if [ -n "$LOGGED_IN_USER" ]; then
    USER_HOME=$(eval echo "~${LOGGED_IN_USER}")
    if [ -d "$USER_HOME" ]; then
        DATA_DIR="${USER_HOME}/.supertool"
        mkdir -p "${DATA_DIR}"
        chown "${LOGGED_IN_USER}" "${DATA_DIR}"
        USER_SKILLS="${DATA_DIR}/skills"
        if [ ! -e "$USER_SKILLS" ]; then
            ln -sf /usr/local/share/supertool/skills "$USER_SKILLS"
            chown -h "${LOGGED_IN_USER}" "$USER_SKILLS" 2>/dev/null || true
        fi

        SKILLS_SRC="/usr/local/share/supertool/skills"
        # 分发 skills 到各编程工具的用户级技能目录（统一 ~/.X/skills 结构）
        # Hermes / QClaw / Trae(国内+国际) / WorkBuddy / Reasonix / Claude Code / Codex / zcode 等（~/.agents）
        for SKILL_TARGET in "${USER_HOME}/.hermes/skills" \
                            "${USER_HOME}/.qclaw/skills" \
                            "${USER_HOME}/.trae-cn/skills" \
                            "${USER_HOME}/.trae/skills" \
                            "${USER_HOME}/.workbuddy/skills" \
                            "${USER_HOME}/.reasonix/skills" \
                            "${USER_HOME}/.claude/skills" \
                            "${USER_HOME}/.codex/skills" \
                            "${USER_HOME}/.agents/skills"; do
            if [ -d "$SKILLS_SRC" ]; then
                mkdir -p "${SKILL_TARGET}"
                for skill_dir in "$SKILLS_SRC"/*/; do
                    [ -d "$skill_dir" ] || continue
                    skill_name=$(basename "$skill_dir")
                    [ -n "$skill_name" ] || continue
                    skill_file="${skill_dir}SKILL.md"
                    [ -f "$skill_file" ] || continue
                    target_dir="${SKILL_TARGET}/${skill_name}"
                    mkdir -p "${target_dir}"
                    cp -f "$skill_file" "${target_dir}/SKILL.md"
                done
                chown -R "${LOGGED_IN_USER}" "${SKILL_TARGET}" 2>/dev/null || true
            fi
        done
    fi
fi
echo "✅ SuperTool installed successfully"
exit 0
POSTINST
        chmod 755 "$DEB_DIR/root/DEBIAN/postinst"

        dpkg-deb -b "$DEB_DIR/root" "$PKG_OUTPUT/SuperTool-${VERSION}-linux-amd64.deb"
        rm -rf "$DEB_DIR"
        echo "✅ deb → $PKG_OUTPUT/SuperTool-${VERSION}-linux-amd64.deb"
    fi
}

# ═══════════════════════════════════════════
# Windows: 生成 .exe (NSIS) + .msi (WiX)
# ═══════════════════════════════════════════
build_windows_all() {
    local arch="$1"
    build_cli "$arch"
    tauri_build "$arch"

    mkdir -p "$PKG_OUTPUT"

    # ── 1. 复制原生 .exe (NSIS) ──
    local EXE_FILE=""
    for d in target/release/bundle/nsis/*.exe target/release/bundle/*.exe; do
        if [ -f "$d" ]; then EXE_FILE="$d"; break; fi
    done
    if [ -n "$EXE_FILE" ]; then
        cp -f "$EXE_FILE" "$PKG_OUTPUT/"
        echo "✅ exe → $PKG_OUTPUT/$(basename "$EXE_FILE")"
    fi

    # ── 2. 复制原生 .msi (WiX) ──
    local MSI_FILE=""
    for d in target/release/bundle/msi/*.msi; do
        if [ -f "$d" ]; then MSI_FILE="$d"; break; fi
    done
    if [ -n "$MSI_FILE" ]; then
        cp -f "$MSI_FILE" "$PKG_OUTPUT/"
        echo "✅ msi → $PKG_OUTPUT/$(basename "$MSI_FILE")"
    fi

    echo "💡 Windows: CLI 已通过 tauri.conf.json resources 打包进应用"
}

# ═══════════════════════════════════════════
# 分发到各平台
# ═══════════════════════════════════════════
dispatch_build() {
    local arch="$1"
    local os
    os="$(uname)"

    case "$os" in
        Darwin)
            build_macos_all "$arch"
            ;;
        Linux)
            build_linux_all "$arch"
            ;;
        MINGW*|MSYS*|CYGWIN*|Windows_NT)
            build_windows_all "$arch"
            ;;
        *)
            echo "❌ 不支持的操作系统: $os"
            exit 1
            ;;
    esac
}

# ═══════════════════════════════════════════
# macOS: 生成单个架构的增强 .pkg（含 CLI + Skills）
# 参数: $1=架构(arm64/x64/native), $2=输出目录(可选，默认 PKG_OUTPUT)
# ═══════════════════════════════════════════
build_pkg_one() {
    local arch="$1"
    local out_dir="${2:-$PKG_OUTPUT}"
    mkdir -p "$out_dir"

    # 根据 arch 确定 Tauri 编译目标
    local target_flag=""
    if [ "$arch" = "x64" ] || [ "$arch" = "x86_64" ]; then
        target_flag="--target x86_64-apple-darwin"
    elif [ "$arch" = "arm64" ] || [ "$arch" = "aarch64" ]; then
        target_flag="--target aarch64-apple-darwin"
    fi

    build_cli "$arch"

    # shellcheck disable=SC2086
    pnpm tauri build --bundles app $target_flag

    local arch_label=""
    if [ "$arch" = "x64" ] || [ "$arch" = "x86_64" ]; then
        arch_label="-x64"
    elif [ "$arch" = "arm64" ] || [ "$arch" = "aarch64" ]; then
        arch_label="-arm64"
    fi

    local APP_PATH=""
    # Tauri 2.x: with --target, bundle goes to target/<triple>/release/bundle/
    local bundle_search_paths="target/release/bundle/macos/*.app target/release/bundle/osx/*.app"
    # 检查 target 特定路径
    if [ -n "$target_flag" ]; then
        local target_triple=""
        case "$arch" in
            x64|x86_64) target_triple="x86_64-apple-darwin" ;;
            arm64|aarch64) target_triple="aarch64-apple-darwin" ;;
        esac
        if [ -n "$target_triple" ]; then
            bundle_search_paths="target/${target_triple}/release/bundle/macos/*.app ${bundle_search_paths}"
        fi
    fi
    for d in $bundle_search_paths; do
        if [ -d "$d" ]; then APP_PATH="$d"; break; fi
    done
    if [ -z "$APP_PATH" ]; then
        echo "❌ .app bundle not found"; exit 1
    fi
    echo "📱 Found app: $APP_PATH"
    verify_app_version "$APP_PATH" || exit 1

    # 关键：linker-signed 让本地网络权限永久失效（详见 resign_adhoc 注释）。
    # 必须在 pkgbuild 之前重签，否则装到用户机器上的仍是无效签名。
    sign_macos_bundle "$APP_PATH" || exit 1

    # 最终交付物校验：app bundle 内嵌的 CLI 必须与目标架构一致。
    # tauri.conf.json 的 resources 把 ../target/release/stool 打进
    # Contents/Resources/_up_/target/release/stool，postinstall 再从这里
    # 装到 /usr/local/bin。若这里架构错了，用户装完就是错的 CLI。
    local embedded_cli="${APP_PATH}/Contents/Resources/_up_/target/release/stool"
    if [ -f "$embedded_cli" ]; then
        local cli_out cli_arch="" want_arch=""
        cli_out=$(file -b "$embedded_cli" 2>/dev/null || echo "")
        case "$cli_out" in
            *x86_64*) cli_arch="x86_64" ;;
            *arm64*)  cli_arch="arm64" ;;
        esac
        case "$arch" in
            x64|x86_64) want_arch="x86_64" ;;
            arm64|aarch64) want_arch="arm64" ;;
        esac
        if [ -n "$want_arch" ] && [ "$cli_arch" != "$want_arch" ]; then
            echo "❌ app 内置 CLI 架构不符：期望 [$want_arch]，实际 [${cli_arch:-未知}]"
            echo "   路径: $embedded_cli"
            echo "   提示：先跑 ./build.sh pre-build $arch 重建 CLI，再打包"
            exit 1
        fi
        if [ -n "$want_arch" ]; then
            echo "✅ app 内置 CLI 架构校验通过: [$cli_arch]"
        fi
    else
        echo "⚠️ app 内未找到内置 CLI: $embedded_cli（pkg 安装时会跳过 CLI 分发）"
    fi

    local PKG_DIR="pkg-build"
    rm -rf "$PKG_DIR"
    mkdir -p "$PKG_DIR/scripts"

    # 创建 component plist：禁止 macOS 26 上 pkgbuild 的自动 bundle relocate
    # 用 --component-plist 显式传递，防止 pkgbuild 忽略
    cat > "$PKG_DIR/component.plist" << 'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
    <dict>
        <key>BundleIsRelocatable</key>
        <false/>
        <key>BundleIsVersionChecked</key>
        <true/>
        <key>RootRelativeBundlePath</key>
        <string>Applications/SuperTool.app</string>
    </dict>
</array>
</plist>
PLIST

    # macOS 26.4.1+: pkgbuild --component 有 bug，bundle 路径会相对 CWD 解析
    # 导致 app 被装到 build 目录而非 /Applications。改用 --root 更可靠。
    cat > "$PKG_DIR/scripts/postinstall" << 'POSTINSTALL'
#!/bin/bash
set -e
# postinstall 参数: $1=包路径, $2=目标卷("/"), $3=安装位置("/" for --root)
# 硬编码路径，因为一定安装到 /Applications
# 安装位置推导：优先 $3（pkg 安装目标根），兜底 /Applications（兼容默认安装）
APP_DIR="${3:-/}/Applications/SuperTool.app"
[ -d "$APP_DIR" ] || APP_DIR="/Applications/SuperTool.app"
echo "🔧 SuperTool postinstall... (APP_DIR=$APP_DIR)"

CLI_SRC="${APP_DIR}/Contents/Resources/_up_/target/release/stool"
if [ -f "$CLI_SRC" ]; then
    mkdir -p /usr/local/bin
    if ! cp -f "$CLI_SRC" /usr/local/bin/stool; then
        echo "❌ 复制 stool 到 /usr/local/bin 失败（请检查权限/空间）" >&2
        exit 1
    fi
    chmod 755 /usr/local/bin/stool
    CLI_VER=$(/usr/local/bin/stool version 2>/dev/null | grep -o 'v[0-9.]*' | head -1 || echo "?")
    echo "✅ stool → /usr/local/bin/stool (${CLI_VER:-?})"
else
    # 不因 CLI 缺失让整个 pkg 安装失败（app 已装好，用户可用 GUI；CLI 可由 App 启动检测补装）
    echo "⚠️ 未找到 app 内置 CLI: ${CLI_SRC}（App 启动时会检测并提示一键安装）" >&2
fi

SKILLS_SRC="${APP_DIR}/Contents/Resources/_up_/skills"
if [ -d "$SKILLS_SRC" ]; then
    mkdir -p /usr/local/share/supertool/skills
    cp -R "$SKILLS_SRC"/* /usr/local/share/supertool/skills/ 2>/dev/null || true
    echo "✅ skills → /usr/local/share/supertool/skills"
else
    echo "⚠️ 未找到内置 skills 目录，跳过技能分发" >&2
fi

LOGGED_IN_USER=$(stat -f '%Su' /dev/console 2>/dev/null || echo "")
if [ -n "$LOGGED_IN_USER" ] && [ "$LOGGED_IN_USER" != "root" ]; then
    USER_HOME=$(dscl . -read "/Users/${LOGGED_IN_USER}" NFSHomeDirectory 2>/dev/null | cut -d' ' -f2 || echo "/Users/${LOGGED_IN_USER}")
    if [ -n "$USER_HOME" ] && [ -d "$USER_HOME" ]; then
        # ~/.supertool/skills symlink
        DATA_DIR="${USER_HOME}/.supertool"
        mkdir -p "${DATA_DIR}"
        chown "${LOGGED_IN_USER}" "${DATA_DIR}"
        USER_SKILLS="${DATA_DIR}/skills"
        if [ ! -e "$USER_SKILLS" ]; then
            ln -sf /usr/local/share/supertool/skills "$USER_SKILLS"
            chown -h "${LOGGED_IN_USER}" "$USER_SKILLS"
            echo "✅ Symlink: ${USER_SKILLS} -> /usr/local/share/supertool/skills"
        fi

        # 分发 skills 到各编程工具的用户级技能目录（统一 ~/.X/skills 结构）
        # Hermes / QClaw / Trae(国内+国际) / WorkBuddy / Reasonix / Claude Code / Codex / zcode 等（~/.agents）
        for SKILL_TARGET in "${USER_HOME}/.hermes/skills" \
                            "${USER_HOME}/.qclaw/skills" \
                            "${USER_HOME}/.trae-cn/skills" \
                            "${USER_HOME}/.trae/skills" \
                            "${USER_HOME}/.workbuddy/skills" \
                            "${USER_HOME}/.reasonix/skills" \
                            "${USER_HOME}/.claude/skills" \
                            "${USER_HOME}/.codex/skills" \
                            "${USER_HOME}/.agents/skills"; do
            if [ -d "$SKILLS_SRC" ]; then
                mkdir -p "${SKILL_TARGET}"
                for skill_dir in "$SKILLS_SRC"/*/; do
                    [ -d "$skill_dir" ] || continue
                    skill_name=$(basename "$skill_dir")
                    [ -n "$skill_name" ] || continue
                    skill_file="${skill_dir}SKILL.md"
                    [ -f "$skill_file" ] || continue
                    target_dir="${SKILL_TARGET}/${skill_name}"
                    mkdir -p "${target_dir}"
                    cp -f "$skill_file" "${target_dir}/SKILL.md"
                done
                chown -R "${LOGGED_IN_USER}" "${SKILL_TARGET}" 2>/dev/null || true
                echo "✅ skills → ${SKILL_TARGET}"
            fi
        done
    fi
fi
echo "✅ SuperTool installation complete!"
exit 0
POSTINSTALL
    chmod 755 "$PKG_DIR/scripts/postinstall"

    # macOS 26.4.1+: pkgbuild --component 有 bug，改用 --root
    rm -rf "$PKG_DIR/root"
    mkdir -p "$PKG_DIR/root/Applications"
    cp -Rf "$APP_PATH" "$PKG_DIR/root/Applications/SuperTool.app"
    pkgbuild --root "$PKG_DIR/root" \
        --component-plist "$PKG_DIR/component.plist" \
        --identifier "com.fufengyuan.supertool" \
        --version "$VERSION" \
        --install-location "/" \
        --scripts "$PKG_DIR/scripts" \
        "$out_dir/SuperTool-${VERSION}${arch_label}.pkg"

    rm -rf "$PKG_DIR"
    echo "✅ pkg → $out_dir/SuperTool-${VERSION}${arch_label}.pkg"
}

case "$MODE" in
  pre-build)
    build_cli "$ARCH"
    ;;
  dmg)
    # 只生成 dmg，不生成 pkg
    build_cli "$ARCH"

    # 根据 ARCH 确定 Tauri 编译目标
    target_flag=""
    if [ "$ARCH" = "x64" ] || [ "$ARCH" = "x86_64" ]; then
        target_flag="--target x86_64-apple-darwin"
    elif [ "$ARCH" = "arm64" ] || [ "$ARCH" = "aarch64" ]; then
        target_flag="--target aarch64-apple-darwin"
    fi

    # 只出 .app；dmg 用 hdiutil 自建（不依赖 Tauri 的 bundle_dmg.sh / Finder 美化）
    # shellcheck disable=SC2086
    pnpm tauri build --bundles app $target_flag
    mkdir -p "$PKG_OUTPUT"

    arch_label=""
    if [ "$ARCH" = "x64" ] || [ "$ARCH" = "x86_64" ]; then
        arch_label="-x64"
    elif [ "$ARCH" = "arm64" ] || [ "$ARCH" = "aarch64" ]; then
        arch_label="-arm64"
    fi
    DMG_APP="$(locate_macos_app "$ARCH")" || DMG_APP=""
    if [ -n "$DMG_APP" ]; then
        make_macos_dmg "$DMG_APP" "$PKG_OUTPUT/SuperTool-${VERSION}${arch_label}.dmg" "SuperTool"
    else
        echo "❌ 找不到 .app，无法生成 dmg"
        exit 1
    fi
    ;;
  pkg)
    # 只生成 pkg installer（含 CLI + Skills），跳过 dmg
    case "$ARCH" in
      both|dual|all)
        # arm64 + x64 分别出包，统一收进一个目录
        BOTH_DIR="$PKG_OUTPUT/pkg"
        rm -rf "$BOTH_DIR"
        mkdir -p "$BOTH_DIR"
        build_pkg_one arm64 "$BOTH_DIR"
        build_pkg_one x64 "$BOTH_DIR"
        echo "✅ 双架构 pkg 已归拢 → $BOTH_DIR/"
        ls -1 "$BOTH_DIR"/*.pkg
        ;;
      *)
        build_pkg_one "$ARCH"
        ;;
    esac
    ;;
  full)
    # 同时生成 dmg + pkg
    dispatch_build "$ARCH"
    ;;
  *)
    echo "用法: $0 {pre-build|dmg|pkg|full} [native|arm64|x64|all|both]"
    echo "  pkg both  → arm64 + x64 两个 .pkg 归拢到 target/release/pkg/"
    exit 1
    ;;
esac
