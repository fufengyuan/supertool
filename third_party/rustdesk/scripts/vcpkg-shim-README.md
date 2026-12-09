# vcpkg-shim：让 RustDesk 在没有 vcpkg 的机器上编过

> 用途：本地/CI 复现 RustDesk 的 C 依赖链（libyuv / libvpx / aom / opus），绕开完整 vcpkg 安装。
> 平台：macOS（arm64 默认，Intel 自动切 `x64-osx`）
> 脚本：[`scripts/build-vcpkg-shim.sh`](../scripts/build-vcpkg-shim.sh)

## 为什么需要它

`libs/scrap/build.rs` 调用 `find_package()`，查找顺序是：

1. Linux + `linux-pkg-config` feature → pkg-config
2. 设了 `VCPKG_ROOT` → `$VCPKG_ROOT/installed/<triplet>/{lib,include}`
3. 都没设 → Homebrew `/opt/homebrew/Cellar/<name>`

三个包必须齐，因为 `build.rs` 无条件生成三份 bindgen 绑定：

```rust
find_package("libyuv");                                            // 仅链接 + 头文件
gen_vcpkg_package("libvpx", "vpx_ffi.h", "vpx_ffi.rs", "^[vV].*");  // bindgen
gen_vcpkg_package("aom",    "aom_ffi.h", "aom_ffi.rs", "^(aom|AOM|OBU|AV1).*");
gen_vcpkg_package("libyuv","yuv_ffi.h", "yuv_ffi.rs", ".*");
```

另有一个独立依赖也吃同一个 `VCPKG_ROOT`：`magnum-opus`（git 依赖）的 `build.rs` 调
`find_package("opus")` 并 `#include <opus/opus_multistream.h>`，所以 **opus 也必须放进 shim**，
否则报 `fatal error: 'opus/opus_multistream.h' file not found`。

而 `libs/scrap/src/common/convert.rs:7` 是**无条件** `include!(yuv_ffi.rs)`，所以 libyuv 绕不开。

两个现实障碍：

| 障碍 | 说明 |
|---|---|
| Homebrew 已移除 libyuv | `brew search libyuv` 只剩 `libuv`/`libuvc`，无法 fallback 到第 3 条路 |
| 完整 vcpkg 装不动 | bootstrap 要 cmake，且从 GitHub 直连下载很慢 |

所以这个脚本自建 libyuv、其余取 Homebrew，产出**同形状**的目录，让 `build.rs` 无从分辨。

## 用法

```bash
brew install libvpx aom opus libvmaf    # libyuv 由脚本自建，Homebrew 没有

./scripts/build-vcpkg-shim.sh                        # 默认输出 <repo>/.vcpkg-shim（已 gitignore）
./scripts/build-vcpkg-shim.sh --prefix /opt/shim     # 输出到指定目录
./scripts/build-vcpkg-shim.sh --jobs 12              # 并行编译 libyuv

export VCPKG_ROOT="$(pwd)/.vcpkg-shim"
cargo build --features tauri-embed --no-default-features
```

参数一览：

| 参数 | 作用 | 默认 |
|---|---|---|
| `--prefix DIR` | 输出目录（等价旧版的裸参数） | `<repo>/.vcpkg-shim` |
| `--triplet NAME` | vcpkg triplet | 按 `uname -m` 自动 |
| `--jobs N` | libyuv 并行编译数 | `hw.ncpu` |
| `-h, --help` | 打印脚本头部说明 | — |

产物：

```
<prefix>/installed/<triplet>/lib/{libyuv.a,libvpx.a,libaom.a,libopus.a}
<prefix>/installed/<triplet>/include/{libyuv/,vpx/,aom/,opus/}
```

## 在 SuperTool 里怎么用

SuperTool 把 RustDesk 作为引擎编进 Tauri 宿主，编译目标就是同一个 crate，因此**同一个 shim 直接复用**，不需要第二套依赖。做法有两种，任选：

**A. 构建前调脚本（推荐，SuperTool 在 CI 或首次构建时执行）**

```bash
# 在 RustDesk 仓库里生成 shim，位置放在 third_party 之外，避免污染 vendor 目录
cd path/to/rustdesk
./scripts/build-vcpkg-shim.sh --prefix "$HOME/.cache/rustdesk-vcpkg-shim"

# 回到 SuperTool 构建，把 VCPKG_ROOT 指过去
cd path/to/supertool
export VCPKG_ROOT="$HOME/.cache/rustdesk-vcpkg-shim"
cargo tauri build            # 或 cargo build
```

**B. 一次性生成，长期复用**

shim 是纯静态产物，不随 RustDesk 源码变动。生成一次后，把 `VCPKG_ROOT` 写进 SuperTool 的构建环境（`.cargo/config.toml` 的 `[env]`、shell profile，或 CI secret 指向的缓存目录）即可；只有升级 Homebrew 里的 `libvpx`/`aom`/`opus` 时重跑一次。

```toml
# supertool/.cargo/config.toml（可选）
[env]
VCPKG_ROOT = { value = "/Users/you/.cache/rustdesk-vcpkg-shim", force = false }
```

注意事项：

- `VCPKG_ROOT` 必须指向**前缀**（含 `installed/` 的那一层），不是 `installed/arm64-osx`。
- 别把 shim 提交进 SuperTool 的 `third_party`：`libyuv.a`/`libaom.a` 合起来约 7 MB，且是机器相关产物。
- 两个项目**共用同一个 shim 目录**是安全的，脚本只写不读对方的状态。
- 若 SuperTool 用 `cargo tauri build` 打包 macOS App，`rustflags` 里的
  `-sectcreate __CGPreLoginApp` 等参数由 RustDesk 仓库的 `.cargo/config.toml` 提供；SuperTool 侧
  需要自己保证同样的 `rustflags`，否则签名/沙箱行为会不同。这与 shim 无关，但一起踩坑的概率高。

## 关键坑：aom 带 libvmaf

Homebrew 的 aom 是**开启 libvmaf** 编译的，`libaom.a` 里 `vmaf.c.o` 会引用
`_vmaf_init` / `_vmaf_read_pictures` 等 14 个符号，而官方 vcpkg 的 aom port 把 vmaf 编译掉了。
直接复制会在**链接二进制时**炸（`cargo check` 不报，`cargo build` 才报）：

```
Undefined symbols for architecture arm64:
  "_vmaf_init", referenced from:
      _aom_init_vmaf_context in libscrap-....rlib[482](vmaf.c.o)
ld: symbol(s) not found for architecture arm64
```

`libs/scrap/build.rs` 只会发 `cargo:rustc-link-lib=static=aom`，不会再发 `-l vmaf`，
所以**必须把 libvmaf 的目标文件合并进 libaom.a**。脚本已经这么做：

```bash
VMAF_DIR=$(ls -d /opt/homebrew/Cellar/libvmaf/*/ | sort -V | tail -1)
cd "$(mktemp -d)"
ar x "$AOM_DIR/lib/libaom.a"
mkdir vmaf && cd vmaf && ar x "$VMAF_DIR/lib/libvmaf.a" && cd ..
for f in vmaf/*.o; do b=$(basename "$f"); [ -e "$b" ] || mv "$f" .; done
rm -rf vmaf
libtool -static -o libaom.a *.o
```

本机实测版本：**aom 3.13.2** + **libvmaf 3.0.0**，合并后 `libaom.a` 约 5.8 MB。
合并后 `nm -u libaom.a | grep vmaf` 仍有 168 条**未定义**引用是正常的——它们由同一归档内部的
对象互相解析，链接期不会报错。

不要用 `RUSTFLAGS=-l vmaf` 绕过：`RUSTFLAGS` 会整体覆盖 RustDesk 仓库
`.cargo/config.toml` 里 macOS 必需的 `-sectcreate __CGPreLoginApp __cgpreloginapp /dev/null`，
产生另一个更难查的链接问题。

## 验证 shim 是否可用

```bash
export VCPKG_ROOT=<prefix>
cargo build -p scrap                       # 只编 C 封装层，最快
cargo build --features tauri-embed --no-default-features   # 整条引擎链
```

`cargo check` **不能**替代 `cargo build`：aom/vmaf 这类符号缺失只在最终链接阶段暴露。
