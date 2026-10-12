# 升级包已构建就绪（2026-10-13）

> 承接 [upgrade-backup.md](upgrade-backup.md)。
> **构建已完成、系统未被改动、备份就绪** —— 只剩「装或不装」的决定。

## 已完成的三步

### 1. 备份 ✓

    ~/stool-backups/stool-v7.32.2-20261013-033036
    21,199,360 bytes · sha256 6bbd2df910d1ffa9c6b532e2...

### 2. 安全检查 ✓

93 个提交：命令 140 → 145，无删除，数据库无破坏性 DDL，无需迁移。

### 3. 构建 ✓

    ./build.sh pkg native        # 耗时 5m21s
    → target/release/SuperTool-7.60.2.pkg   （25,051,462 bytes）
    → target/release/bundle/macos/SuperTool.app

    包内 CLI: Contents/Resources/_up_/target/release/stool (21,540,672 bytes)

**关键验证：构建过程未改动系统**

    /usr/local/bin/stool  仍为 v7.32.2
    大小 21,199,360 bytes、sha256 与备份一致

原因：`build.sh pkg` 只生成安装包；写入 /usr/local/bin 是包的
**postinstall 脚本**在做，只有实际安装 .pkg 时才触发。

### 4. 包内 CLI 含本次修复（已实测）✓

直接运行包内的 CLI 二进制验证：

    包内 CLI  audit list --help  →  支持 --actor-name          ✓
    包内 CLI  mcp cicd_list      →  正常返回 cicdConfigs       ✓
    系统版    audit list --help  →  不支持 --actor-name        ✗

→ **装上这个包，2026-10-13 的修复才真正生效。**
（此前所有实测都基于 dev 构建，与日常使用的二进制不是同一个。）


### 5. 包完整性验证（已实测）✓

    pkgutil --payload-files  → 结构完整
    Scripts/postinstall      → 存在，逻辑正确
    包内 CLI 路径            → ./Applications/SuperTool.app/Contents/
                                Resources/_up_/target/release/stool
    与 postinstall 期望路径  → **完全一致**（安装后 CLI 会正确落到
                                /usr/local/bin/stool）

**⚠️ 包未签名**（`pkgutil --check-signature` → `Status: no signature`）：

    安装时 macOS Gatekeeper 会提示「无法验证开发者」。
    这是本仓库既有的构建方式（非本次问题），
    选择「仍要打开」即可继续；CLI 与 app 的功能不受影响。

    构建日志里的 4 次 `write: Permission denied` 是 AppleDouble
    资源叉（`._*` 文件）的写入失败，不影响包内主体内容 ——
    已通过 pkgutil 解析确认结构完整。

## 剩下的唯一动作（需你执行或授权）

    # 方式一：打开安装包（GUI）
    open target/release/SuperTool-7.60.2.pkg

    # 方式二：命令行安装（需 sudo）
    sudo installer -pkg target/release/SuperTool-7.60.2.pkg -target /

    验证：stool --help | head -1     # 应显示 v7.60.2

## 回退（若安装后有问题）

    cp ~/stool-backups/stool-v7.32.2-20261013-033036 /usr/local/bin/stool
    chmod +x /usr/local/bin/stool

## 附注

target/release/ 下还有历史 pkg（7.24.0 / 7.31.1 / 7.32.2 / 7.46.1）——
说明这是既有流程，非本次首次构建。