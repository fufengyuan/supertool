# 06 — 重复 DDL 与缺失迁移审计

> 只读审计，未修改任何源码。所有建库验证都走应用真实的 `core/src/db/mod.rs::Database::new`
> （通过 `stool` 真实二进制或直接链接 `supertool-core` 的外部探针 crate），
> 库文件一律建在 `/tmp` 隔离目录，**未接触 `~/.supertool`**。

---

## 1. 一句话结论

**4 张表存在生产级重复 DDL**（`users` / `messages` / `chat_messages` / `file_transfers`，全部在
`db/mod.rs` 与 `db/lan.rs` 各写一份），共 **11 处列级差异**（3 处会直接导致运行时行为分叉，8 处
NOT NULL / DEFAULT 语义漂移）；**重复表里的 `progress` 列已完成修复且经实测双向兼容**，但
**`chat_messages.content` / `file_transfers.fileName` / `file_transfers.fileSize` 三处的 NOT NULL 差异
完全没有迁移，也不会被告警**；此外重复 DDL 之外还发现 **2 处独立的「DDL 加了列、迁移没加」**
（`note_groups.createdAt`、`nginx_locations.descr`），两者都能实测复现运行时失败。

---

## 2. 重复表清单

判定口径：**生产代码路径**（排除 `#[cfg(test)]` 模块与 `tests/` 目录）里出现 ≥2 次
`CREATE TABLE <表名>`。DDL 抽取脚本对每个文件先按花括号配对剥离 `#[cfg(test)] mod`，再正则匹配。

| # | 表名 | 位置 A | 位置 B | 是否被 `init_db` 执行 | 实际生效方 |
|---|------|--------|--------|----------------------|-----------|
| 1 | `users` | [`db/mod.rs:312`](../../core/src/db/mod.rs#L312) | [`db/lan.rs:9`](../../core/src/db/lan.rs#L9) | 都执行 | **A（mod.rs）** |
| 2 | `messages` | [`db/mod.rs:321`](../../core/src/db/mod.rs#L321) | [`db/lan.rs:23`](../../core/src/db/lan.rs#L23) | 都执行 | **A（mod.rs）** |
| 3 | `chat_messages` | [`db/mod.rs:333`](../../core/src/db/mod.rs#L333) | [`db/lan.rs:35`](../../core/src/db/lan.rs#L35) | 都执行 | **A（mod.rs）** |
| 4 | `file_transfers` | [`db/mod.rs:350`](../../core/src/db/mod.rs#L350) | [`db/lan.rs:52`](../../core/src/db/lan.rs#L52) | 都执行 | **A（mod.rs）** |

### 非重复项（已核实，明确排除）

下列出现「同名表 ≥2 次 `CREATE TABLE`」但**不是**重复 DDL 缺陷，故不计入：

| 表名 | 出现位置 | 排除理由 |
|------|---------|---------|
| `assistant_skills` | [`assistant_skills.rs:158`](../../core/src/db/assistant_skills.rs#L158)（生产）<br>[`:487`](../../core/src/db/assistant_skills.rs#L487) / [`:522`](../../core/src/db/assistant_skills.rs#L522)（`#[cfg(test)]`） | 后两处是单测里刻意造「老库」的夹具，生产路径唯一 |
| `wireguard_configs` | [`db/mod.rs:289`](../../core/src/db/mod.rs#L289)（生产）<br>[`wireguard.rs:206`](../../core/src/db/wireguard.rs#L206)（`#[cfg(test)]`） | 同上，测试夹具 |
| `web_users` | [`web_users.rs:82`](../../core/src/db/web_users.rs#L82)（生产）<br>[`im.rs:557`](../../core/src/db/im.rs#L557)（`#[cfg(test)]`） | 测试夹具只建 3 列；生产已由 `init_db` → `web_users::init_users_table` 统一建表（见 §7 迁移史） |
| `web_ownership` | [`webserver/src/ownership.rs:22`](../../webserver/src/ownership.rs#L22) | **单一定义**，非重复；但不在 core 建表路径里，见 §5 附注 |
| `im_conversations` / `im_messages` / `im_files` | [`im.rs:18`](../../core/src/db/im.rs#L18) / [`:30`](../../core/src/db/im.rs#L30) / [`:42`](../../core/src/db/im.rs#L42) | **全项目唯一一份**。已用 `git log -p` 确认自 `bd19c08f`（2026-09-12）创建后**从未改动过一行**，无重复、无历史形态 |
| `lan_settings` | [`db/lan.rs:18`](../../core/src/db/lan.rs#L18) | **单一定义**，无重复 |

---

## 3. 逐列差异详表

严重度排序口径：
- **P0 = 会导致运行时失败或数据分叉**（同一份代码在新库/老库上行为不同，或直接报错）
- **P1 = 语义不一致但当前代码路径不触发失败**（潜伏缺陷，改一行代码就会爆）
- **P2 = 无害冗余**（约束只在一边更严格，而所有写入路径都显式给了值）

> 「新装库」= 由 `db/mod.rs` 先建表；「老库」= 由早期版本 `db/lan.rs` 先建表（或已存在同结构表）。

### P0 — 会导致运行时失败 / 行为分叉

| 表 | 列 | `db/mod.rs` 定义 | `db/lan.rs` 定义 | 差异性质 |
|----|----|------------------|------------------|---------|
| `chat_messages` | `content` | `TEXT NOT NULL DEFAULT ''`<br>[mod.rs:339](../../core/src/db/mod.rs#L339) | `TEXT`（可空、无默认）<br>[lan.rs:41](../../core/src/db/lan.rs#L41) | **新装库拒绝 NULL**；老库接受 NULL。Rust 结构体是 `Option<String>`（[lan.rs:115](../../core/src/db/lan.rs#L115)）。<br>实测：新库插入 `content=NULL` → `NOT NULL constraint failed: chat_messages.content`；同一条 SQL 在老库 → `OK`。<br>当前无任何写入路径传 `None`（已全量 grep `content: None` = 0 命中），故尚未在生产炸；但**任何未来「文件消息不填 content」的改动都会只在新装库上失败**，且错误在低频路径。 |
| `file_transfers` | `fileName` | `TEXT NOT NULL DEFAULT ''`<br>[mod.rs:356](../../core/src/db/mod.rs#L356) | `TEXT NOT NULL`（无默认）<br>[lan.rs:58](../../core/src/db/lan.rs#L58) | **老库拒绝省略该列**。实测两边都省略 `fileName`：老库 `NOT NULL constraint failed: file_transfers.fileName`，新库 `OK`。<br>备份导入路径安全（`default_value()` 对 NOT NULL 无默认列会填零值，[backup.rs:719](../../core/src/logic/backup.rs#L719)），但任何手写 INSERT / 新调用方会分叉。 |
| `file_transfers` | `fileSize` | `INTEGER`（可空）<br>[mod.rs:357](../../core/src/db/mod.rs#L357) | `INTEGER NOT NULL`（无默认）<br>[lan.rs:59](../../core/src/db/lan.rs#L59) | **老库拒绝省略该列**。实测省略 `fileSize`：老库失败、新库 `OK`（存成 NULL）。<br>Rust 侧 `file_size: i64`（非 Option，[lan.rs:152](../../core/src/db/lan.rs#L152)），正常写入没问题；但「列可空」与「结构体不可空」本身矛盾——一旦老库里出现 NULL（例如备份从新库导入到老库），`row.get::<_, i64>("fileSize")` **会直接报错**，整行解码失败。 |

### P1 — 语义不一致，当前路径不触发

| 表 | 列 | `db/mod.rs` 定义 | `db/lan.rs` 定义 | 差异性质 |
|----|----|------------------|------------------|---------|
| `chat_messages` | `status` | `TEXT NOT NULL DEFAULT 'pending'`<br>[mod.rs:344](../../core/src/db/mod.rs#L344) | `TEXT DEFAULT 'sent'`<br>[lan.rs:46](../../core/src/db/lan.rs#L46) | **默认值语义相反**（`pending` vs `sent`）。实测：新库省略 `status` 得到 `"pending"`；老库得到 `"sent"`。<br>两处都是错的——生产代码实际写入的状态值是 `sending` / `sent` / `receiving` / `received` / `completed` / `error`（[lan.rs:2326](../../core/src/lan.rs#L2326)、[lan.rs:1935](../../core/src/lan.rs#L1935)、[lan.rs:1151](../../core/src/lan.rs#L1151)、[lan.rs:912](../../core/src/lan.rs#L912)、[lan.rs:2628](../../core/src/lan.rs#L2628)、[lan.rs:2465](../../core/src/lan.rs#L2465)），**从来不省略 status**，所以默认值永远不会被用到。属「空转的语义分叉」，一旦某条 INSERT 省略 status 就会分叉。 |
| `messages` | `type` | `TEXT NOT NULL DEFAULT 'text'`<br>[mod.rs:328](../../core/src/db/mod.rs#L328) | `TEXT DEFAULT 'text'`<br>[lan.rs:30](../../core/src/db/lan.rs#L30) | NOT NULL 漂移（默认值相同）。写入路径显式给值，不触发。 |
| `messages` | `read` | `INTEGER NOT NULL DEFAULT 0`<br>[mod.rs:330](../../core/src/db/mod.rs#L330) | `INTEGER DEFAULT 0`<br>[lan.rs:32](../../core/src/db/lan.rs#L32) | NOT NULL 漂移（默认值相同）。同上。 |
| `messages` | `content` | `TEXT NOT NULL DEFAULT ''`<br>[mod.rs:327](../../core/src/db/mod.rs#L327) | `TEXT NOT NULL`（无默认）<br>[lan.rs:29](../../core/src/db/lan.rs#L29) | DEFAULT 漂移。两边都 NOT NULL，写入必给值，不触发。 |
| `chat_messages` | `type` | `TEXT NOT NULL DEFAULT 'text'`<br>[mod.rs:340](../../core/src/db/mod.rs#L340) | `TEXT DEFAULT 'text'`<br>[lan.rs:42](../../core/src/db/lan.rs#L42) | NOT NULL 漂移。 |
| `chat_messages` | `read` | `INTEGER NOT NULL DEFAULT 0`<br>[mod.rs:347](../../core/src/db/mod.rs#L347) | `INTEGER DEFAULT 0`<br>[lan.rs:49](../../core/src/db/lan.rs#L49) | NOT NULL 漂移。 |
| `file_transfers` | `status` | `TEXT NOT NULL DEFAULT 'pending'`<br>[mod.rs:359](../../core/src/db/mod.rs#L359) | `TEXT DEFAULT 'pending'`<br>[lan.rs:61](../../core/src/db/lan.rs#L61) | NOT NULL 漂移（默认值相同，此处两边语义正确）。 |

### P2 — 已无差异（历史事故，现为「新老库等值」）

| 表 | 列 | `db/mod.rs` | `db/lan.rs` | 现状 |
|----|----|-------------|-------------|------|
| `chat_messages` | `progress` | `REAL DEFAULT 0`<br>[mod.rs:345](../../core/src/db/mod.rs#L345) | `REAL DEFAULT 0`<br>[lan.rs:47](../../core/src/db/lan.rs#L47) | **已修复**（`6111cf5a`，2026-11-26 把 `lan.rs` 的 `INTEGER` 改成 `REAL`）。新库实测亲和性 = `REAL`。 |
| `file_transfers` | `progress` | `REAL DEFAULT 0`<br>[mod.rs:360](../../core/src/db/mod.rs#L360) | **仍是 `INTEGER DEFAULT 0`**<br>[lan.rs:62](../../core/src/db/lan.rs#L62) | ⚠️ **只修了一半**：`chat_messages` 改了，`file_transfers` 的同型 DDL **没改**。见下方专项说明。 |
| `users` | 全部 6 列 | [mod.rs:312-319](../../core/src/db/mod.rs#L312) | [lan.rs:9-16](../../core/src/db/lan.rs#L9) | **逐字节相同**，纯冗余，无差异。 |

### 专项：`file_transfers.progress` 的「修复残留」

`6111cf5a` 的 diff 只改了 `chat_messages`：

```
-            progress INTEGER DEFAULT 0,
+            progress REAL DEFAULT 0,
```

`file_transfers` 在同一个 `execute_batch` 里、紧跟着 16 行之后，**没被一起改**。影响评估（实测）：

- 新装库：`file_transfers.progress` = `REAL`（由 `db/mod.rs` 决定）→ 与实际亲和性一致；
- 老库：`INTEGER` → 仍然与 `db/mod.rs` 不一致；
- **读写双向都安全**：`f64` 的 `FromSql` 同时接受 `Integer` 与 `Real`
  （`rusqlite-0.32.1/src/types/from_sql.rs:154-162`），实测老库`INTEGER`列里存 `100` 读回
  `100.0`；写入 `0.0` 到 `INTEGER` 列被 SQLite 亲和性转成整数存储，读回也是 `100.0`。
- **结论：这不是当前故障，但是一颗哑弹**。任何人日后照 `chat_messages` 的注释去「对齐」时会发现
  两份 DDL 里还有一处 `INTEGER`，容易误判成「还没修完所以可以改回 i64」。

---

## 4. 哪份 DDL 实际生效

### 调用顺序（[`db/mod.rs:103`](../../core/src/db/mod.rs#L103) 起）

```rust
pub fn init_db(conn: &Connection) -> Result<()> {
    conn.execute_batch(r#" ... 48 张表 ... "#)?;      // mod.rs:104-782
    // ... 68 条 ALTER TABLE 迁移 ...                 // mod.rs:784-1133
    cicd_tables::init_cicd_tables(conn)?;             // mod.rs:1135
    lan::init_lan_tables(conn)?;                      // mod.rs:1136  ← 重复 DDL 在这里
    im::init_im_tables(conn)?;                        // mod.rs:1137
    web_users::init_users_table(conn)?;               // mod.rs:1141
    user_totp::init_user_totp_table(conn)?;           // mod.rs:1143
    assistant_skills::init_assistant_skills_table(conn)?;  // mod.rs:1145
    assistant_skills::seed_builtin_skills(conn)?;      // mod.rs:1146
}
```

唯一入口 [`Database::new`](../../core/src/db/mod.rs#L1156) → `init_db`。已全量 grep 确认
**没有任何生产路径绕过它建库**（`init_lan_tables` 的其它调用点仅 `lan.rs` 的两个 `#[cfg(test)]` 夹具）。

### 对全新安装的机器

`CREATE TABLE IF NOT EXISTS` 对已存在的表**完全不执行**（SQLite 语义：仅检查存在性，不比对列）。
`mod.rs` 的 48 表批次在 `lan.rs` 之前跑完，所以 4 张重复表**全部拿到 `mod.rs` 的定义**：

| 表 | 新装库最终定义 | 实测确认 |
|----|---------------|---------|
| `users` | `mod.rs`（两份相同） | 6 列，与两份都一致 |
| `messages` | **`mod.rs`**：`content NOT NULL DEFAULT ''`、`type NOT NULL DEFAULT 'text'`、`read NOT NULL DEFAULT 0` | `sqlite_master` 输出与 `mod.rs` 逐字一致 |
| `chat_messages` | **`mod.rs`**：`content NOT NULL DEFAULT ''`、`status NOT NULL DEFAULT 'pending'`、`progress REAL`、`read NOT NULL DEFAULT 0` | 同上 |
| `file_transfers` | **`mod.rs`**：`fileName NOT NULL DEFAULT ''`、`fileSize` 可空、`status NOT NULL DEFAULT 'pending'`、`progress REAL` | 同上 |

### 对老库（已存在旧表）

同样全部保持老结构——`lan.rs` 的 5 条 `CREATE TABLE IF NOT EXISTS` **一条都不会生效**，
它就是纯死代码（除了 `lan_settings`，那张表只有它建）。

### 历史形态确认（用 `git log -S` 逐版本查证）

- `mod.rs` 的这 4 张表 DDL **自仓库首个提交 `46536a0a`（2026-05-08）就存在**，且当时的
  `chat_messages.content` 已是 `NOT NULL DEFAULT ''`、`status` 已是 `NOT NULL DEFAULT 'pending'`。
- `lan.rs` 的 4 张表 DDL 同样自 `46536a0a` / `f697be2a` 就存在，`content` 一直是裸 `TEXT`。
- 即：**这个分叉从第一天就在，不是后来演化的产物**。历史上「老库是 INTEGER」的机器，
  其 `chat_messages` 只可能由**更早的非本仓库版本**（或手工/其它工具）创建；
  本仓库任何一次全新安装拿到的都是 `REAL`。
  ⚠️ 这一点必须诚实标注：**我无法从本仓库 git 历史中复现「老库是 INTEGER」的成因**，
  只能确认「本仓库的 `lan.rs` DDL 里写的是 `INTEGER`」以及「`db/mod.rs` 永远先执行」。
  按现有代码，**全新安装不可能得到 `INTEGER`**。

---

## 5. 缺失的 ALTER 迁移清单

### 5.1 重复表相关：**全部缺失（0 条迁移）**

全量 grep 结果：`core` / `tauri` / `webserver` / `cli` 里针对 `chat_messages` / `messages` /
`users` / `lan_settings` / `im_*` 的 `ALTER TABLE` **只有 1 条**，就是已修好的那条幽灵列：

```
core/src/db/mod.rs:834   ALTER TABLE file_transfers ADD COLUMN localUserId TEXT
```

其余**一条都没有**。所以下表全部需要补：

| # | 目标 | 需要的 SQL | 风险等级 | 说明 |
|---|------|-----------|---------|------|
| M1 | `chat_messages.content` 的 NOT NULL 分叉 | SQLite **不支持** `ALTER COLUMN`，只能重建表 | **高**（重建表会丢索引/触发器，且 WAL 下需事务） | 更划算的做法：**不改老库**，把 `mod.rs` 的 DDL 也改成可空（`content TEXT`），让两边一致；因为 Rust 侧本来就是 `Option<String>`。**推荐这个方向**。 |
| M2 | `file_transfers.fileName` 的 NOT NULL+DEFAULT 分叉 | `UPDATE file_transfers SET fileName='' WHERE fileName IS NULL`（老库该列本来就 NOT NULL，NULL 不可能存在）→ **实际不需要迁移** | 低 | 只需**改 `lan.rs` 的 DDL** 与 `mod.rs` 对齐（加 `DEFAULT ''`）。老库该列已是 NOT NULL，行为只会更宽松。 |
| M3 | `file_transfers.fileSize` 的 NOT NULL 分叉 | 同上：`UPDATE ... SET fileSize=0 WHERE fileSize IS NULL` 老库无 NULL → **不需要迁移** | 低 | 改 `lan.rs` DDL 与 `mod.rs` 对齐（去掉 NOT NULL），或反过来把 `mod.rs` 加上 NOT NULL（**不推荐**：会拒绝合法的 NULL 文件大小）。 |
| M4 | `file_transfers.progress` 残留 `INTEGER` | 无（`f64` 双向兼容，**不需要迁移**） | 无 | 只需把 `lan.rs:62` 的 `INTEGER` 改成 `REAL`，消掉误导性死代码。 |
| M5 | `chat_messages.status` 默认值相反 | 无（默认值从未被使用） | 无 | 统一 `lan.rs:46` 为 `NOT NULL DEFAULT 'pending'`，或干脆两边都去掉默认值。 |
| M6 | `messages.{content,type,read}` / `chat_messages.{type,read}` / `file_transfers.status` 的 NOT NULL 漂移 | 无 | 无 | 只改 `lan.rs` DDL 对齐即可。 |
| M7 | `im_conversations` / `im_messages` / `im_files` | **未发现问题，不需要任何迁移** | — | 三表全项目唯一一份 DDL，创建后从未变更（`git log -p` 已验证）。逐列 `PRAGMA table_info` 与 DDL 完全一致。 |
| M8 | `lan_settings` | **未发现问题，不需要任何迁移** | — | 单一定义，2 列，无历史形态。 |
| M9 | `users` | **未发现问题，不需要任何迁移** | — | 两份 DDL 逐字节相同。 |

### 5.2 重复 DDL 之外，另外查出的真实缺迁移（**这是本次审计最有价值的发现**）

按同一套方法（逐版本抽 DDL → 对比当前 DDL 的列 → 与全仓 `ALTER TABLE` 取差集）扫出，
并**逐条实测复现**：

| # | 表.列 | 何时加入 DDL | 是否有 ALTER | 实测后果 | 严重度 |
|---|-------|-------------|-------------|---------|--------|
| **M10** | `note_groups.createdAt` | `2178b7df`（2026-05-17）加入 DDL，当时只加了建表列，**没加 ALTER** | ❌ 无。只有 `updatedAt` 有迁移（[mod.rs:854](../../core/src/db/mod.rs#L854)） | **能复现运行时失败**。造一个 `note_groups(id, name)` 形态的老库（正是 2026-05-09 ~ 05-17 之间的真实 DDL，见 `81d175d6:core/src/db/mod.rs`），跑 `Database::new` 后列仍只有 `["id","name","updatedAt"]`，然后<br>`INSERT INTO note_groups (id,name,createdAt,updatedAt)` → **`table note_groups has no column named createdAt`**<br>即**新建笔记分组每次必失败**。<br>⚠️ 现有回归测试 [`core/tests/note_group_legacy_migration.rs`](../../core/tests/note_group_legacy_migration.rs) **抓不到**：它的夹具是老结构 `id,name,icon,sortOrder,createdAt`（**带 createdAt**），恰好绕过了缺口。 | **P0** |
| **M11** | `nginx_locations.descr` | `9aa70018`（2026-05-14）加入 DDL | ❌ 无（`nginx_locations` 一条 `ALTER` 都没有） | **能复现运行时失败**。造对应时点的老库后跑 `Database::new`，列里没有 `descr`，然后<br>`INSERT INTO nginx_locations (..., sort, descr, createdAt)`（[nginx.rs:1292-1295](../../core/src/db/nginx.rs#L1292) 的真实 SQL）→ **`table nginx_locations has no column named descr`**<br>即**新建 Nginx location 每次必失败**。 | **P0** |

补充：`nginx_certs` 那 26 个凭据列看似「缺迁移」，实际上是**动态循环**生成的
（[mod.rs:1024-1056](../../core/src/db/mod.rs#L1024)），我的静态 grep 会漏掉，已人工核实**有迁移**；
`nginx_basic_settings.{name,value}` 也曾有迁移（`d7805147`），后来被 `fbd3f169` 改写成
「DROP + CREATE 重建」，再被 `b4f7f254` 整体删除（注释写「table dropped manually」）——
即**依赖用户手工处理**，属有意为之的历史遗留，不算本次新发现。

### 5.3 缺失迁移的完整建议 SQL

```sql
-- M10: note_groups.createdAt（老库是 id+name，或 id+name+icon+sortOrder+createdAt）
ALTER TABLE note_groups ADD COLUMN createdAt TEXT NOT NULL DEFAULT '';
UPDATE note_groups SET createdAt = COALESCE(NULLIF(updatedAt,''), datetime('now'))
  WHERE COALESCE(createdAt,'') = '';
-- 注意：第一句在「已有 createdAt」的库上会报 duplicate column，与现有风格一致用 let _ = 忽略

-- M11: nginx_locations.descr
ALTER TABLE nginx_locations ADD COLUMN descr TEXT NOT NULL DEFAULT '';

-- M2/M3（若决定对齐到 mod.rs）：仅需改 lan.rs 的 DDL，无需 ALTER（老库无 NULL）
-- M1（若决定对齐）：推荐改 mod.rs 的 DDL 为 `content TEXT`，而非重建老表
```

---

## 6. 幽灵列 / 漏写 NOT NULL 列清单

### 6.1 幽灵列（代码写入的列在表里不存在）

**未发现新的幽灵列。** 三路交叉验证全部干净：

| 方法 | 覆盖范围 | 结果 |
|------|---------|------|
| 自建正则扫描（INSERT 列表 + UPDATE SET，折行/续行已处理） | `core/src/**` + `tauri/src/**` + `webserver/src/**` + `cli/src/**` 全部 `.rs` | **0 处**（唯一命中 `tauri/src/tests/database.rs:175` 的 `users.age`，是它自建的内存测试表，与真实表无关） |
| 项目自带脚本 [`scripts/sql_schema_check.py`](../../scripts/sql_schema_check.py) | 同上，三类检查（INSERT / UPDATE SET / SELECT） | 在**新装库**和**模拟老库**上都报「三类检查全部通过」 |
| 手工核对题面点名的 `file_transfers.localUserId` | [`lan.rs:275`](../../core/src/db/lan.rs#L275) 的 INSERT、[`lan.rs:463`](../../core/src/db/lan.rs#L463) 的 WHERE | **已修复**：两处 DDL 都有 `localUserId`（[mod.rs:363](../../core/src/db/mod.rs#L363) / [lan.rs:65](../../core/src/db/lan.rs#L65)），且 [mod.rs:834](../../core/src/db/mod.rs#L834) 有 ALTER 兜底老库。实测插入+读回成功。 |

### 6.2 漏写 NOT NULL 且无 DEFAULT 的列

**未发现。** 扫描逻辑：对每条 `INSERT INTO t (cols...)`，从 `PRAGMA table_info` 取
`notnull=1 AND dflt_value IS NULL AND pk=0` 的列集合，与写入列集合求差；差集非空即报警。

全仓结果：**0 处**。

（历史实例 `add_note_group` 漏写 `updatedAt` 已修，现 [`notes.rs:275`](../../core/src/logic/notes.rs#L275)
写全 4 列；历史实例 `subtasks.updatedAt` 也已修，见 [mod.rs:899](../../core/src/db/mod.rs#L899) 的注释与迁移。）

### 6.3 附注：`web_ownership` 不在 core 建表路径里（非缺陷，但值得记录）

[`backup.rs:47`](../../core/src/logic/backup.rs#L47) 的 `EXPORT_TABLES` 和
[`backup.rs:116`](../../core/src/logic/backup.rs#L116) 的 `GENERIC_TABLES` 都登记了 `web_ownership`，
但它由 [`webserver/src/ownership.rs:19`](../../webserver/src/ownership.rs#L19) 的
`init_ownership_table` 创建，只被 `tauri/src/embedded_web.rs:37` 与 `cli/src/main.rs:244` 调用
（桌面端不起 Web 服务时**不会创建**）。已实测：纯 `stool todo list` 建出的库里**没有** `web_ownership`。
备份导出遇到不存在的表会静默跳过（[`backup.rs:167`](../../core/src/logic/backup.rs#L167)
的 `no such table` → `Ok(None)`），所以**不会报错、也不会丢已有数据**；但 `test_all_business_tables_are_covered_by_backup`
这类「全覆盖」断言在此表上只对「起过 Web 服务的库」成立。建议在报告里备注，不算 DDL 缺陷。

---

## 7. 建议的修复顺序

按「影响面 × 触发概率」排序。影响面标记：🆕 新装库受影响 / 🗄️ 老库受影响 / 🌐 都受影响。

| 顺序 | 动作 | 影响面 | 理由 |
|------|------|--------|------|
| **1** | 给 `note_groups` 补 `createdAt` 迁移（M10） | 🗄️ 老库（新装库已有该列，不受影响） | 唯一一个**已确证会让功能 100% 失败**且**现有测试抓不到**的缺口：老库上「新建笔记分组」必失败。且夹具已存在（`note_group_legacy_migration.rs`），补一条用例即可锁死。 |
| **2** | 给 `nginx_locations` 补 `descr` 迁移（M11） | 🗄️ 老库 | 同上，老库上「新建 Nginx location」必失败。与第 1 项完全同型，一并修最省成本。 |
| **3** | 让 `lan.rs` 的 4 张表 DDL 与 `mod.rs` **完全一致**，或直接**删掉 `lan.rs` 里那 4 条死 DDL** | 🆕 新装库（因为新装库实际拿的是 `mod.rs`，删掉死代码不改变任何行为） | 这是**消除缺陷源头**的一步。`lan.rs` 那 4 条 `CREATE TABLE IF NOT EXISTS` 里，3 条永远不生效、1 条（`lan_settings`）必须保留。**最干净的做法：只留 `lan_settings`，其余删掉并加注释指向 `mod.rs`**。这样后续任何人不会再去改一份不生效的 DDL。 |
| **4** | 修 `file_transfers.progress` 的残留 `INTEGER` → `REAL`（M4） | 🌐 都不受影响（纯注释/一致性） | 低风险收尾，防止后来者误判「还没修完」。 |
| **5** | 判定 `chat_messages.content` 的 NOT NULL 走向（M1） | 🆕 新装库（若选择放宽到可空） | Rust 侧是 `Option<String>`，DDL 侧新库是 NOT NULL——两者矛盾。推荐**放宽 `mod.rs` 的 DDL 为 `content TEXT`**（不需要动老库、不需要重建表）。若不动，则必须保证永不传 `None`，并补一条「传 None 必须失败」的显式测试把语义钉住。 |
| **6** | 对齐 `chat_messages.status` 默认值（M5），并给出状态值全集常量 | 🌐 都不受影响 | `pending` / `sent` 都没被用到；真正的状态值是 `sending/sent/receiving/received/completed/error`。建议抽 `pub const` 消除魔法字符串，顺带让两份 DDL 的默认值一致。 |
| **7** | 把「重复 DDL 检测」变成常驻防线 | — | 现在有 `sql_schema_check.py`（SQL 列名 vs schema）和 `schema_drift_check.py`（新库 vs 真库），但**没有**「同一张表被定义两次」的检查。建议加一条：扫所有 `CREATE TABLE`（排除 `#[cfg(test)]`），同名即失败。这条能一次性防住本类问题的复发。 |

### 明确「不需要做」的项

- `im_conversations` / `im_messages` / `im_files`：**未发现问题**，单一定义，无历史形态，无缺迁移，逐列与 DDL 一致，实测三表 insert/唯一约束均正常。
- `users`：两份 DDL 逐字节相同，**未发现问题**。
- `lan_settings`：单一定义，**未发现问题**。
- `file_transfers.localUserId` 幽灵列：**已修复且实测通过**。
- 幽灵列 / 漏写 NOT NULL 列：**全仓未发现新问题**。

---

## 附：验证方法与可复现命令

```bash
# 1) 用真实二进制建一个全新库（隔离 HOME，绝不碰 ~/.supertool）
TMP=$(mktemp -d) && HOME=$TMP ./target/release/stool todo list
sqlite3 $TMP/.supertool/supertool.db "SELECT sql FROM sqlite_master WHERE name='chat_messages'"

# 2) 项目自带的两套审计脚本
python3 scripts/sql_schema_check.py --db $TMP/.supertool/supertool.db

# 3) 重复 DDL 检测（排除 #[cfg(test)] 后按表名分组）
#    见本报告 §2，脚本思路：花括号配对剥离 test 模块 → 正则 CREATE TABLE → Counter

# 4) 缺迁移检测（逐版本抽 DDL → 对比当前列 → 与全仓 ALTER 取差集）
#    本次用它查出 M10 / M11，并已用「造老库 + Database::new + 跑真实 INSERT」实测复现
```

**未触碰 `~/.supertool`**：所有实验库都在 `/tmp/ddl-audit.*`、`/tmp/ddl-old.*`、
`/tmp/probe_*_<pid>/` 下，由 `mktemp -d` / `std::env::temp_dir()` 生成。
**未修改任何源码**：`git status --short` 在审计前后均为空。
