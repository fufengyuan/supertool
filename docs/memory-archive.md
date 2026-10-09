# 记忆归档（从 MEMORY.md 拆出的细节层）

> `MEMORY.md` 只留"改动前必须知道的结论"。这里放完整根因与过程，
> 以及从 MEMORY.md 拆出的历史细节。按主题分节。

## CI/CD 配置向导（2026-09-24 三轮修复后）

- **分组是「派生数据」不是实体**（2026-10-08）：`get_cicd_groups` = `SELECT DISTINCT groupName FROM cicd_configs`，**空分组在库里不存在**。前端用 `localGroups` 兜住「新建但无配置引用」的分组，`loadConfigs` 合并远端结果。**空分组仅当前会话可见，刷新即消失** —— 要持久化得加独立表并同步三端 + 备份。
- **分组入口**：侧边栏头部「新建分组」、分组头 hover 三操作（在此分组新建 / 重命名 / 删除）、向导分组字段的「+」就地展开。「未分组」是内置分组，禁止新建/重命名/删除。
- **区分「派生数据」与「用户偏好」**：`resetRepoDerivedState()` 只能重置**能由输入重新推导**的（branches / modules / scanned / deployPath）。**`monolithMode`、`libSeparate` 是用户显式选择，绝不重置**（曾致多模块项目在换仓库后被悄悄降级成单体）。
- **`Option<String>` 的 `Some("")` 不是 None**（三条历史 bug 同一根因）：`opt.as_deref().or(fallback)` 对 `Some("")` **不回退**。凡配置字段一律 `.as_deref().filter(|s| !s.trim().is_empty())` 再 `or_else`。已踩：`sshKeyPath`、`build_tool`、`local_path`。
- **`userInitiated` 语义**：由 `@change` 传入表示"用户主动指定仓库"，必须**忽略 `_lastHandledRepoId` 去重**且**无条件覆盖 `localPath`**。
- **换仓库 vs 重选同仓库**：前者弹确认（模块会被替换），后者不弹（`isSameRepo = id === _lastHandledRepoId`）。
- **`onRepoChange` 有 `@change` 与 `watch(gitRepoId)` 两个触发源**，靠 `_lastHandledRepoId` 去重防双跑；且有 `if (repoSwitchConfirm.show) return` 防 watch 绕过确认弹窗。
- **惰性回填反模式**：`if (!field) field = newValue` 在"切换上下文"场景必错。改用独立布尔标记（`userPickedLocalDir` / `userEditedDeployPath`），换仓库时重置。
- **启动类检测（`has_spring_boot_main`）不要凭猜测收紧**：改识别规则前**必须用真实仓库验证**。

## Web 安全（2026-10-02/03 加固后）

- **三层防护叠加**：①配对门控（`remote/gate.rs`，靠 CF 头识别隧道公网流量）；②JWT 走 **httpOnly Cookie**（`auth.rs`）；③应用层报文加密（`msg_crypto.rs` + `src/utils/msg-crypto.ts`，X25519+HKDF+AES-256-GCM）。**Cookie 与报文加密是配合不是替代** —— 加密密钥终在 JS 里，防不住 XSS。
- **Cookie `Secure` 必须按请求动态决定**：`request_is_https()` 读 `X-Forwarded-Proto`/`CF-Visitor`/`Forwarded`。本地 http 加 `Secure` 会被浏览器直接丢弃导致登录不上。
- **报文加密 seq 防重放必须用滑动窗口**（`REPLAY_WINDOW=256`），不能要求严格递增（HTTP/1.1 多连接并行，到达顺序 ≠ 发送顺序）。前端 `globalSeq` 必须**全局单调**。
- **转发头（CF-Connecting-IP/XFF）只在 TCP 对端为回环时采信**，否则可伪造 IP 绕过限流。
- **审计日志记真实客户端 IP**（隧道场景 TCP 对端恒为 127.0.0.1）。
- **⚠️ `std::sync::Mutex` 不可重入**：调用链任一环再取同一锁会**永久死锁**（进程活着但 HTTP 全超时）。`state.core.db()` 是 `Arc<Mutex<Database>>`，`login_handler` 踩过。**用 `{}` 块明确锁范围。**
- **`decrypt_password` 解码失败会返回原文**（兼容历史明文）；安全敏感场景用 `decrypt_password_strict`。
- 用户登录 TOTP 在 `core/logic/user_totp.rs` + `user_totp` 表，**与 `mfa_secrets`（第三方服务器凭据）语义不同**。恢复码一次性、哈希存储。`totp-required` 时验证码框**动态出现**；输入按格式分流：`^\d{6}$`→`totpCode`，否则→`recoveryCode`。

## 图像处理 · 美颜算法细节（2026-10-08）

**美颜零依赖**（不引入 MediaPipe：40.6MB 含两份 13MB wasm、桌面端不能走 CDN）：
- **磨皮用引导滤波而非双边滤波**：双边 O(n·k²)，半径 8 → 每像素 289 采样 → 卡死；引导滤波用**盒式均值** O(n)，同样保边且快一个数量级。
- **⚠️ `eps` 必须按 0..255 像素方差量级标定**：皮肤瑕疵 var≈150、边缘 var≈16000；eps 取几十 → `var/(var+eps)≈1` → **磨皮几乎无效**。现用 `40 + (1-pe)^2 * 20000`。**回纹理（texture）是"美颜"与"糊掉"的分界线**。
- **液化用反向采样**；**权重 `(1-t²)²` 而非线性**（线性在半径边缘留"圆形台阶"）；**必须读副本**（就地写会拖影撕裂）。
- **局部调整改参数必须能自动创建 region 笔迹**（只改"待用参数"不建笔迹 → 滑块动了画布纹丝不动）。

## 图像处理 · rembg 抠图（2026-10-08）

- 托管 venv 在 `<数据目录>/python-env`，探测优先级 `SUPERTOOL_PYTHON` > 托管 venv > `VIRTUAL_ENV` > 裸命令 > 系统路径；**base 必须版本化优先**。
- 默认模型 **1.02GB**，超时 20 分钟。**必须调 `rembg` 可执行文件**（`python -m rembg` 不可用）。
- `rembg_install` 刻意不经 Web 暴露（服务器跑 pip install = RCE 级）。

## 图像处理 · 其余约束（2026-10-08）

- **拼图是独立合成模型**，独立 `useCollage`，只复用纯几何层。拼图用 `contain`（**不能裁掉用户照片**，与背景图 cover 语义相反）。
- **水印画在元素之前**（不被滤镜调色）；尺寸/边距用**比例（占短边）**；平铺用**错行布局**；旋转**绕块中心**。
- **笔迹图层**（`Stroke`，`kind: brush|mosaic|blur|region`）：补点用 `densifyPoints`（间距 ≤ 笔刷半径/3）。
- **`applyBoxBlur` 不能因某方向 =1 像素就整体早退**（会让细长区域完全不被模糊）。
- **HSL 色相距离必须用环形最短距离**（350° 与 10° 差 20° 而非 340°），否则"调红色"只作用一半。低饱和像素（S<0.02）跳过。
- **锐化单独一遍且读原始副本**。**导出扩展名跟随实际格式**；裁剪后的宽高输入**以左上角为锚点**。
- **文件**：`utils/imageOps.ts`（纯几何/绘制/像素运算，~2900 行）、`composables/{useImageEditor,useCollage}.ts`、`views/image/ImageProcessor.vue`、`components/image/*.vue`。

## AI 换脸 · 完整调试过程（2026-10-09）

目标：把源脸换到画布中最大的人脸。模型三件套 `det`(SCRFD) + `rec`(ArcFace) + `swapper`(InSwapper)。
**纯 onnxruntime 手写**，不引 `insightface`（会连带拉 opencv 几十 MB）；仅开发期用 insightface 做基准对照后卸载。

五个坑（逐一实测校准，详见 day log）：
1. SCRFD 预处理必须 `RGB + (x-127.5)/128`。不归一化 → stride 8 输出满屏 0.7~0.8 假高分（看着"能检测"但框全错）；归一化后 stride 8 最高仅 0.05，真脸由 **stride 16** 以 0.888 命中。
2. 特征图边长必须 `fm = input_size // stride`。写成 `fmc * (8 // stride)` 会被整数除法坑死（`8//16 = 0` → stride 16/32 网格退化为 0 → 一张脸都检不到）。
3. bbox/kps delta 乘 `stride`（与官方一致）。曾误判为 `stride²` —— 那是**漏归一化**的连带症状（不归一化时 delta 偏小，看着"要放大 8 倍"才像脸）。
4. **skimage `warp` 变换方向**（最容易错，两个方向搞反都得到**全 0 图**）：`warp` 语义 = 输出像素 p 取 `input[tform(p)]`，tform 作用在 **output→input**。对齐图（输出 = 112/128）→ 用 **`inverse`**；贴回原图（输出 = 原图）→ 用**正向**。
5. inswapper 预处理是 **`/255`**（官方 `input_mean=0.0, input_std=255.0`），**不是** ArcFace 那套 `(x-127.5)/128`。用错输出整片死黑（mean 0.073 vs 正确 0.549）。且 source 特征**必须先乘 `emap`**（模型内最后一个初始化器 `buff2fs`，图上标为未使用，必须调用方施加）再 L2 归一化，否则换出来的人不像源脸。

关键实现选择：
- **emap 缓存在模块级变量**（不是 session 上）：session 每次新建，挂 session 上缓存永不命中，每次换脸都要多花几秒解析 554MB ONNX。
- **目标脸只取位置不取特征**：换脸是把源脸特征写进目标脸姿态，目标脸自己的特征用不上 → 走 `_detect_faces` 而非 `_detect_and_embed`，省一次 ArcFace 推理。
- **贴回用椭圆软掩码 + 羽化**（不是矩形贴，直贴留方形接缝）；椭圆比矩形好，因为人脸大致是椭圆，矩形会连带换掉四周背景。
- 源脸必须是独立照片（用户手里现成的），天然不在画布上 → 只能让用户选文件；目标脸取"画面中最大的人脸"，无需用户操作。
- 新增依赖 `scikit-image`（相似变换对齐）、`onnx`（读 emap）。`find_ai_python_face()` 单独探测这两项，缺了给**精准补装命令**而不是笼统的"环境不可用"。

**许可证硬约束**：inswapper / buffalo_l 均为 InsightFace 预训练模型，**仅供非商业研究用途**。本开源项目符合该限制；前端已加显式告知，禁止商用。

**Web 端刻意不开放** —— 与 `image_remove_bg` 同属 GUI/本地模型边界，无需登记 dispatch。

**验证**：检测与 insightface 官方逐像素一致（bbox [375,82,607,432] vs [375,82,608,432]，score 0.888 相同）；端到端 Obama×Lena → 51512 像素在脸区变化、光照/肤色/接缝自然。
