# 升级准备：已备份当前安装的 stool（2026-10-13）

> 为 `stool` 升级（v7.32.2 → 7.60.2）做准备。**备份已完成，升级未执行。**

## 备份信息

    路径      ~/stool-backups/stool-v7.32.2-20261013-033036
    大小      21,199,360 bytes（与源完全一致，cmp 校验通过）
    sha256    6bbd2df910d1ffa9c6b532e2...
    权限      可执行（chmod +x 已确认）

源：`/usr/local/bin/stool`（SuperTool CLI v7.32.2，Oct 8 10:25）

## 回退方法（若升级后发现问题）

    cp ~/stool-backups/stool-v7.32.2-20261013-033036 /usr/local/bin/stool
    chmod +x /usr/local/bin/stool
    stool --help          # 应显示 v7.32.2

## 升级前的核对结论（已完成）

见 [installed-vs-repo-gap.md](installed-vs-repo-gap.md)：

    · 93 个提交，命令 140 → 145，**无命令被删除**
    · 新增 5 个（AcmeCheck / Issue / Renew / Sync / Targets，nginx 相关）
    · 数据库无 DROP / ALTER / DELETE FROM → **无需数据迁移**

## 待执行（需你决定时机）

    ./build.sh pkg native      # package.json: build:pkg
    详见 docs/build-packaging.md

**未执行的原因**：替换 /usr/local/bin/stool 是系统级操作，
影响日常工具。备份已就绪，随时可执行，但时机由你定。