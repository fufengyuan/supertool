# ============================================================
# SuperTool Linux deb 构建镜像
# ============================================================
#
# 为什么需要：deb 必须在 Linux 上构建。Tauri 应用链接 Linux 系统动态库
# （webkit2gtk / gtk3 / soup3），macOS 没有这些库，无法交叉编译。
#
# 用法（项目根目录）：
#   docker buildx build --platform linux/amd64 \
#     -f docker/deb-builder.Dockerfile \
#     --output type=local,dest=./dist-deb .
#
# 目标：Debian 13 (trixie) / x86_64

FROM --platform=linux/amd64 debian:trixie AS builder

ENV DEBIAN_FRONTEND=noninteractive
ENV CARGO_HOME=/usr/local/cargo
ENV RUSTUP_HOME=/usr/local/rustup
ENV PATH=/usr/local/cargo/bin:/usr/local/bin:$PATH

# ---- 系统依赖 ----
# Tauri 2 Linux 必需库，一次装全（每缺一个都要重新构建才发现，很浪费时间）
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential curl wget git pkg-config ca-certificates file \
    libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev \
    libjavascriptcoregtk-4.1-dev libayatana-appindicator3-dev \
    librsvg2-dev dpkg-dev libssl-dev zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*

# ---- Rust ----
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable \
    && rustup target add x86_64-unknown-linux-gnu

# ---- Node 22 + pnpm ----
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
    && apt-get install -y --no-install-recommends nodejs \
    && rm -rf /var/lib/apt/lists/* \
    && corepack enable && corepack prepare pnpm@latest --activate

WORKDIR /app

# ---- 依赖层（利用 Docker 缓存）----
# 只拷清单文件，代码改动时这一层可复用
COPY package.json pnpm-lock.yaml ./
COPY Cargo.toml Cargo.lock ./
COPY core/Cargo.toml core/
COPY cli/Cargo.toml cli/
COPY tauri/Cargo.toml tauri/
COPY webserver/Cargo.toml webserver/
COPY third_party/lanchat/src-tauri/Cargo.toml third_party/lanchat/src-tauri/

# 为 COPY 后的空 src 目录占位（cargo 需要目标存在才能解析 workspace）
RUN mkdir -p core/src cli/src tauri/src webserver/src third_party/lanchat/src-tauri/src \
    && for d in core cli tauri webserver third_party/lanchat/src-tauri; do \
         [ -f "$d/src/lib.rs" ] || echo "" > "$d/src/lib.rs"; \
         mkdir -p "$d/src"; done \
    && echo 'fn main() {}' > cli/src/main.rs \
    && echo 'fn main() {}' > tauri/src/main.rs

# 注意：postinstall 会配置 git hooks，容器里没有 .git，跳过它
RUN pnpm install --frozen-lockfile --ignore-scripts || pnpm install --ignore-scripts

# ---- 全部源码 ----
COPY . .

# ---- 构建 ----
# 分两步：前端产物 → Rust 二进制 → tauri deb 打包
#
# ⚠️ 顺序与分层很重要：前端 build 只需 8 秒，但 Rust 全量编译在 QEMU 模拟下要 1-2 小时。
# 把前端放在前面，改前端时不会重编 Rust（Docker 按层缓存）。
RUN pnpm build

# 先编译 CLI：tauri.conf.json 的 bundle.resources 里有 "../target/release/stool"，
# 该文件不存在时 tauri 的 build script 直接失败（实测报
# "resource path ../target/release/stool doesn't exist"）。
# 用 --bins 会连带编译 supertool（其 build script 又依赖 stool），有循环依赖，
# 所以先单独构建 stool。
RUN cargo build --release -p stool --bin stool 2>&1 | tail -20

# 再编译 GUI 二进制。注意不要用 --bins（会重复构建且顺序不可控）。
RUN cargo build --release -p supertool 2>&1 | tail -20

# ⚠️ 必须在 tauri/ 目录下执行：Tauri CLI 从 cwd 向上找 tauri.conf.json，
# 在仓库根目录执行会先命中 third_party/lanchat/src-tauri/tauri.conf.json
# （它的 frontendDist 指向 lanchat 自己的 dist，导致
#  "Unable to find your web assets ... ../dist" 报错，2026-12-05 实测）。
# 这里用 npx 是因为 tauri/ 目录下没有 node_modules。
# 用仓库里已安装的 CLI（绝对路径），避免 npx 联网下载
# 在 tauri/ 子目录执行时，beforeBuildCommand（vue-tsc --noEmit && vite build）
# 会因 PATH 里没有 /app/node_modules/.bin 而报 "vue-tsc: not found"。
# 把根目录的 bin 加进 PATH 即可（前端产物已由上面的 pnpm build 生成，
# 这里 tauri 仍会再跑一次 beforeBuildCommand，属于冗余但无害）。
ENV PATH=/app/node_modules/.bin:$PATH
RUN cd tauri && /app/node_modules/.bin/tauri build --bundles deb 2>&1 | tail -40

# ---- 收拢产物 ----
RUN mkdir -p /out \
    && cp target/release/bundle/deb/*.deb /out/ 2>/dev/null || \
       (echo "❌ 未生成 deb，打印目录:"; ls -R target/release/bundle/ 2>/dev/null | head -30; exit 1)
RUN cp target/release/stool /out/ 2>/dev/null || true
RUN ls -lh /out/

FROM scratch AS export
COPY --from=builder /out/ /
