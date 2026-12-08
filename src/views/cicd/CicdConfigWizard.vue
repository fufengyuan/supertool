<template>
  <div class="flex-1 overflow-y-auto bg-base-200">
    <div class="w-full">
      <!-- Header -->
      <div class="flex items-center justify-between mb-6">
        <div>
          <h3 class="m-0 text-xl font-bold text-base-content flex items-center gap-2">
            <SvgIcon name="rocket" :size="20" /> {{ editing ? '编辑部署配置' : '新建部署配置' }}
          </h3>
          <p class="m-0 mt-1 text-sm text-base-content/60">{{ editing ? '按步骤修改；多环境、健康检查等高级能力在底部「高级设置」中可继续配置' : '按步骤快速创建；多环境、健康检查等高级能力可在创建后继续配置' }}</p>
        </div>
        <div class="flex items-center gap-2">
          <button class="btn btn-ghost btn-sm" @click="emit('cancel')">取消</button>
        </div>
      </div>

      <!-- Steps indicator：移动端隐藏标题只留圆圈，桌面端完整 -->
      <div class="flex items-center gap-0 mb-6 bg-base-100 border border-base-content/10 rounded-xl p-4 max-md:px-3 max-md:overflow-x-auto">
        <template v-for="(s, i) in steps" :key="s.key">
          <div class="flex items-center gap-2 cursor-pointer select-none" :class="i <= step ? 'opacity-100' : 'opacity-40 hover:opacity-70'" @click="goStep(i)">
            <span class="flex items-center justify-center w-7 h-7 rounded-full text-xs font-bold border-2 transition-all"
              :class="i < step ? 'bg-primary border-primary text-white' : i === step ? 'border-primary text-primary' : 'border-base-content/20 text-base-content/50'">
              <SvgIcon v-if="i < step" name="check" :size="14" />
              <template v-else>{{ i + 1 }}</template>
            </span>
            <span class="text-sm font-medium whitespace-nowrap max-md:hidden" :class="i === step ? 'text-primary' : ''">{{ s.title }}</span>
            <span class="text-[11px] font-medium whitespace-nowrap md:hidden" :class="i === step ? 'text-primary' : 'text-base-content/50'">{{ s.title.replace(/与.*/, '').replace(/配置/, '') }}</span>
          </div>
          <div v-if="i < steps.length - 1" class="flex-1 h-px mx-2 md:mx-3 min-w-3 transition-colors duration-300" :class="i < step ? 'bg-primary' : 'bg-base-content/10'" />
        </template>
      </div>

      <!-- Step panels -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-7 max-md:p-4">

        <!-- Step 1: 项目与分支 -->
        <div v-if="step === 0" class="flex flex-col gap-5">
          <div class="wizard-grid flex flex-col gap-y-3 md:grid md:grid-cols-2 md:gap-x-5 md:gap-y-4">
            <div class="col-span-2">
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">Git 仓库 <span class="text-error normal-case tracking-normal">*</span></label>
              <select v-model="draft.gitRepoId" class="select select-bordered w-full bg-base-200" @change="onRepoChange({ userInitiated: true })">
                <option value="">选择 Git 仓库...</option>
                <option v-for="repo in gitRepos" :key="repo.id" :value="repo.id">{{ repo.name }} — {{ repo.path }}</option>
              </select>
              <!-- 空态引导：没有可选的 Git 仓库时直接跳去登记 -->
              <div v-if="!gitRepos?.length" class="flex items-center gap-2 mt-1.5 text-xs text-amber-600">
                <span>还没有 Git 仓库，CI/CD 需要先有仓库才能拉取代码</span>
                <button class="btn btn-xs btn-primary gap-1" @click="goAdd('/git')">
                  去添加 Git 仓库 <SvgIcon name="arrowRight" :size="12" />
                </button>
              </div>
            </div>
            <div>
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">配置名称 <span class="text-error normal-case tracking-normal">*</span></label>
              <input v-model="draft.name" class="input input-bordered w-full bg-base-200" placeholder="例如：用户中心后端" />
            </div>
            <div>
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">分组</label>
              <!-- 默认：下拉选择 + 新建按钮 -->
              <div v-if="!creatingGroup" class="flex gap-1.5">
                <select v-model="draft.groupName" class="select select-bordered w-full bg-base-200 flex-1 min-w-0">
                  <option v-for="g in groups" :key="g" :value="g">{{ g }}</option>
                  <option v-if="draft.groupName && !groups.includes(draft.groupName)" :value="draft.groupName">{{ draft.groupName }}</option>
                </select>
                <button class="btn btn-ghost shrink-0" title="新建分组" @click="startCreateGroup">
                  <SvgIcon name="plus" :size="16" />
                </button>
              </div>
              <!-- 新建中：就地输入，回车确认 / Esc 取消 -->
              <div v-else class="flex gap-1.5">
                <input
                  ref="newGroupInputRef"
                  v-model="newGroupName"
                  class="input input-bordered w-full bg-base-200 flex-1 min-w-0"
                  placeholder="输入分组名称，回车确认"
                  @keydown.enter.prevent="confirmCreateGroup"
                  @keydown.esc.prevent="cancelCreateGroup" />
                <button class="btn btn-primary shrink-0" :disabled="!newGroupName.trim()" @click="confirmCreateGroup">确定</button>
                <button class="btn btn-ghost shrink-0" @click="cancelCreateGroup">取消</button>
              </div>
              <p v-if="creatingGroup && groupError" class="mt-1 text-xs text-error">{{ groupError }}</p>
            </div>
            <div>
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">部署分支</label>
              <div class="flex gap-1.5">
                <select v-model="draft.deployBranch" class="select select-bordered w-full bg-base-200 flex-1 min-w-0">
                  <option value="main">main</option>
                  <option value="master">master</option>
                  <option v-for="b in branches" :key="b" :value="b">{{ b }}</option>
                </select>
                <button class="btn btn-ghost btn-sm shrink-0" :disabled="!draft.gitRepoId || loadingBranches" @click="loadBranches" title="刷新分支列表">
                  <SvgIcon name="refresh" :size="14" :class="{ 'animate-spin': loadingBranches }" />
                </button>
              </div>
            </div>
            <div>
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">本地代码目录</label>
              <div class="flex gap-1.5">
                <input v-model="draft.localPath" @change="onLocalPathEdited" class="input input-bordered w-full bg-base-200 font-mono min-w-0" placeholder="用于扫描构建工具与模块（默认取 Git 仓库根目录，可直接填/粘贴路径）" />
                <button class="btn btn-ghost btn-sm whitespace-nowrap shrink-0" @click="pickLocalDir" title="选择实际代码目录（如 src/xxx，不在仓库根目录时）">
                  <SvgIcon name="folderOpen" :size="14" /> 选择目录
                </button>
                <button v-if="draft.localPath" class="btn btn-ghost btn-sm shrink-0" @click="realignToRepo" title="按当前 Git 仓库重新定位并扫描" :disabled="scanningProj">
                  <SvgIcon name="refresh" :size="14" :class="{ 'animate-spin': scanningProj }" />
                </button>
              </div>
            </div>
            <!-- 构建方式（buildMode）：配置页上唯一入口。
                 0cb4a7f2 删旧表单时把原来的两张模式卡片一并删掉且未在此接手，
                 导致「不要走 cicd-workspace 构建」在界面上完全无法设置（用户反复报障）。 -->
            <div class="col-span-2">
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">构建方式</label>
              <div class="grid grid-cols-2 gap-2 max-md:grid-cols-1">
                <button
                  v-for="opt in BUILD_MODE_OPTIONS"
                  :key="opt.key"
                  type="button"
                  class="flex flex-col items-start gap-1 border-2 rounded-xl px-3 py-2.5 text-left transition-all duration-150"
                  :class="draft.buildMode === opt.key ? 'border-primary bg-primary/10' : 'border-base-content/10 hover:border-primary/60'"
                  :data-build-mode="opt.key"
                  @click="draft.buildMode = opt.key">
                  <span class="flex items-center gap-2 text-sm font-semibold text-base-content">
                    <SvgIcon :name="opt.icon" :size="14" :class="draft.buildMode === opt.key ? 'text-primary' : 'text-base-content/50'" />
                    {{ opt.name }}
                    <span v-if="opt.key === 'local'" class="badge badge-xs badge-ghost">默认</span>
                  </span>
                  <span class="text-[11px] leading-snug text-base-content/50">{{ opt.desc }}</span>
                </button>
              </div>
              <!-- 选中克隆模式时把真实路径摆出来：用户要能一眼确认"到底往哪拷、怎么关" -->
              <p v-if="draft.buildMode === 'git_clone'" class="mt-1.5 text-[11px] text-amber-600 flex items-start gap-1.5">
                <SvgIcon name="alertTriangle" :size="12" class="shrink-0 mt-0.5" />
                <span>
                  构建会在 <code class="bg-base-200 px-1 rounded font-mono">{{ cloneDirPreview }}</code> 内进行（每次部署前 git fetch/pull，与本机目录完全隔离）。
                  想改回本机目录直接选「本地目录构建」即可，无需删任何文件。
                </span>
              </p>
              <p v-else class="mt-1.5 text-[11px] text-base-content/50 flex items-start gap-1.5">
                <SvgIcon name="info" :size="12" class="shrink-0 mt-0.5" />
                <span>直接使用上面的本地代码目录构建，<b>不会</b>复制到 cicd-workspace。</span>
              </p>
            </div>
          </div>
          <div class="flex items-start gap-2 px-3 py-2.5 rounded-lg bg-primary/5 border border-primary/15 text-xs text-base-content/70">
            <SvgIcon name="lightbulb" :size="14" class="shrink-0 mt-0.5" />
            <span>默认按 Git 仓库根目录扫描；若代码在子目录（如 <code class="bg-base-200 px-1 rounded">src/xxx</code>），请用「选择目录」定位实际代码位置，以正确识别构建工具与多模块{{ scanningProj ? '，正在扫描...' : '' }}</span>
          </div>
        </div>

        <!-- Step 2: 构建配置 -->
        <div v-else-if="step === 1" class="flex flex-col gap-5">
          <div>
            <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">构建工具 <span class="text-error normal-case tracking-normal">*</span></label>
            <div class="grid grid-cols-3 gap-2">
              <div v-for="tool in buildTools" :key="tool.key"
                class="flex flex-col items-center px-2 py-3 border-2 rounded-xl cursor-pointer transition-all duration-150 relative hover:border-primary"
                :class="{ 'border-primary bg-primary/10': draft.buildTool === tool.key, 'opacity-40': !tool.available && tool.key !== 'cargo' }"
                :title="tool.available ? tool.name : `${tool.name}（未安装）`"
                @click="draft.buildTool = tool.key">
                <span class="text-2xl mb-1">{{ tool.icon }}</span>
                <span class="text-xs font-semibold text-base-content">{{ tool.name }}</span>
                <span v-if="tool.version" class="text-[10px] text-base-content/60 mt-0.5">{{ tool.version.split(' ')[0] }}</span>
              </div>
            </div>
          </div>
          <template v-if="draft.buildTool === 'maven'">
            <div class="wizard-grid flex flex-col gap-y-3 md:grid md:grid-cols-2 md:gap-x-5 md:gap-y-4">
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">Maven 路径</label>
                <input v-model="draft.mavenHome" class="input input-bordered w-full bg-base-200" placeholder="自动检测 / 如 /opt/homebrew/opt/maven" />
              </div>
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">JDK 路径</label>
                <input v-model="draft.javaHome" class="input input-bordered w-full bg-base-200" placeholder="自动检测 / 如 /opt/homebrew/opt/openjdk" />
              </div>
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">settings.xml</label>
                <input v-model="draft.mavenSettings" class="input input-bordered w-full bg-base-200" placeholder="~/.m2/settings.xml（可留空）" />
              </div>
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">重启脚本</label>
                <input v-model="draft.restartScript" class="input input-bordered w-full bg-base-200" placeholder="./restart.sh" />
              </div>
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">Maven Profile</label>
                <input v-model="draft.mavenProfile" class="input input-bordered w-full bg-base-200" placeholder="prod" />
              </div>
            </div>
          </template>
          <div v-else-if="draft.buildTool === 'cargo'" class="grid grid-cols-2 gap-x-5">
            <div>
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">构建命令</label>
              <input v-model="draft.buildCommand" class="input input-bordered w-full bg-base-200 font-mono" placeholder="cargo build --release --features xxx" />
            </div>
          </div>
          <div v-else-if="['npm', 'pnpm', 'yarn'].includes(draft.buildTool)">
            <div class="wizard-grid flex flex-col gap-y-3 md:grid md:grid-cols-2 md:gap-x-5 md:gap-y-4">
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">{{ draft.buildTool }} 路径</label>
                <input v-model="draft.nodeHome" class="input input-bordered w-full bg-base-200" placeholder="自动检测 / 如 ~/.nvm/versions/node/v20.x" />
              </div>
              <div>
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">构建脚本</label>
                <select v-model="draft.npmScript" class="select select-bordered w-full bg-base-200">
                  <!-- 当前值不在候选列表时兜底显示，避免 select 空白 -->
                  <option v-if="draft.npmScript && !npmScriptOptions.includes(draft.npmScript) && draft.npmScript !== 'custom'" :value="draft.npmScript">{{ draft.npmScript }}（当前配置）</option>
                  <option v-for="s in npmScriptOptions" :key="s" :value="s">{{ s }}</option>
                  <option value="custom">自定义...</option>
                </select>
              </div>
            </div>
            <input v-if="draft.npmScript === 'custom'" v-model="draft.npmCustomScript" class="input input-bordered w-full bg-base-200 mt-3" placeholder="脚本名称" />
          </div>

          <!-- 部署模式：共享组件（单体/多模块）+ Jar/Lib 分离开关；始终展示，不因项目是否多模块而隐藏 -->
          <div class="flex flex-col gap-3">
            <DeployModeSelector
              v-model="monolithMode"
              v-model:libSeparate="libSeparate"
              :deploy-path="draft.deployPath"
            />

            <!-- 多模块部署：模块勾选区 -->
            <div v-if="!monolithMode" class="border border-primary/20 rounded-xl overflow-hidden">
              <div class="flex items-center gap-2 px-4 py-3 bg-primary/5 border-b border-primary/10">
                <SvgIcon name="layers" :size="15" class="text-primary flex-shrink-0" />
                <span class="text-sm font-semibold text-base-content">部署模块</span>
                <span v-if="scanningProj" class="ml-1 loading loading-spinner loading-xs text-primary" />
                <span v-else class="ml-1 text-xs text-base-content/60">识别到 {{ modules.length }} 个模块{{ selectedModules.length ? `，已勾选 ${selectedModules.length} 个` : '' }}</span>
                <span class="ml-auto text-[10px] text-base-content/50">每个模块独立构建并部署到独立远程目录</span>
              </div>
              <div class="p-2 max-h-48 overflow-y-auto flex flex-col">
                <template v-for="(m, idx) in modules" :key="m.moduleName">
                  <div class="flex flex-col px-3 py-2 rounded-lg hover:bg-base-200/60 transition-colors">
                    <div class="flex items-center gap-2.5">
                      <input v-model="m.checked" type="checkbox" class="checkbox checkbox-primary checkbox-sm" />
                      <span class="text-sm font-medium text-base-content">{{ m.moduleName }}</span>
                      <span class="ml-auto text-xs text-base-content/40 font-mono truncate max-w-[45%]" :title="moduleEffectiveDir(m)">
                        {{ m.modulePath }}<template v-if="m.buildPath"> · 构建 {{ m.buildPath }}</template>
                      </span>
                      <button @click="toggleModuleExpand(idx)" class="btn btn-ghost btn-xs text-base-content/50" title="模块配置（路径/产物/过滤）">
                        <SvgIcon name="settings" size="12" />
                      </button>
                    </div>
                    <div v-show="expandedModuleIdx === idx" class="mt-2 pl-8 pr-2 pb-1 flex flex-col gap-2">
                      <div class="wizard-grid grid grid-cols-2 gap-2">
                        <!-- 构建目录：maven 模块同样可编辑（父聚合根 / 子目录都可能与模块目录不同） -->
                        <div>
                          <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">构建目录（留空=模块目录）</label>
                          <input v-model="m.buildPath" class="input input-bordered w-full bg-base-200 text-xs font-mono" :placeholder="m.modulePath ? `留空=./${m.modulePath}` : '如 ./mall-server 或 .'" />
                          <p class="mt-1 text-[10px] text-base-content/35 font-mono break-all leading-snug">实际：{{ moduleEffectiveDir(m) }}</p>
                        </div>
                        <div>
                          <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">产物目录</label>
                          <input v-model="m.outputPath" class="input input-bordered w-full bg-base-200 text-xs font-mono" placeholder="前端 target / dist / build/h5；留空自动检测" />
                        </div>
                        <div>
                          <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">产物文件名（留空=整目录收集）</label>
                          <input v-model="m.artifactName" class="input input-bordered w-full bg-base-200 text-xs font-mono" placeholder="如 seller-api.jar" />
                        </div>
                        <div>
                          <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">产物类型</label>
                          <select v-model="m.artifactType" class="select select-bordered w-full bg-base-200 text-xs">
                            <option value="">自动</option>
                            <option value="jar">jar</option>
                            <option v-if="libSeparate" value="jar-plus-lib">jar + lib</option>
                            <option value="dist">dist</option>
                          </select>
                        </div>
                        <div>
                          <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">构建工具（留空=全局）</label>
                          <select v-model="m.buildTool" class="select select-bordered w-full bg-base-200 text-xs">
                            <option value="">继承全局</option>
                            <option value="maven">Maven</option>
                            <option value="npm">npm</option>
                            <option value="pnpm">pnpm</option>
                            <option value="yarn">yarn</option>
                            <option value="cargo">Cargo</option>
                          </select>
                        </div>
                        <div>
                          <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">远程子目录（相对全局目录）</label>
                          <input v-model="m.deployPath" class="input input-bordered w-full bg-base-200 text-xs font-mono" :placeholder="`默认填模块名（如 ${m.moduleName || 'seller-api'}）`" />
                        </div>
                      </div>
                      <div v-if="!isMavenModule(m)">
                        <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">构建命令（留空=按构建工具与脚本）</label>
                        <input v-model="m.buildCommand" class="input input-bordered w-full bg-base-200 text-xs font-mono" placeholder="如 mvn clean package -DskipTests 或 npm run build:h5" />
                      </div>
                      <div v-if="isMavenModule(m) && libSeparate">
                        <label class="block mb-1 text-[11px] font-medium text-base-content/50 uppercase tracking-wider">lib 过滤规则（每行一个通配模式，仅打包匹配的依赖，留空=全部）</label>
                        <textarea v-model="m.libFilterRules" class="textarea textarea-bordered w-full bg-base-200 text-xs font-mono resize-y leading-relaxed" rows="2" placeholder="*.jar&#10;spring-*.jar" />
                      </div>
                    </div>
                  </div>
                </template>
                <div v-if="!selectedModules.length" class="px-3 py-2 text-xs text-amber-600">
                  未勾选任何模块，将不部署子模块
                </div>
              </div>
            </div>
            <!-- 单体部署：选择主模块（构建目录）+ 构建目录 + 前端产物目录 -->
            <div v-else class="flex flex-col gap-3 rounded-xl border border-primary/20 overflow-hidden">
              <div class="px-3 py-2.5 bg-base-200/60 text-xs text-base-content/60">
                单体部署：整体构建产出单个产物。后端选主模块（jar 所在目录，如商城 <code class="bg-base-100 px-1 rounded">SRC/mall/seller-api</code>）；前端代码目录在子目录或产物目录非 dist 时，请把构建目录留空并单独填「产物目录」
              </div>
              <div class="px-3 pb-3 flex flex-col gap-2.5">
                <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">构建目录（主模块）</label>
                <select v-model="draft.parentBuildPath" class="select select-bordered w-full bg-base-200">
                  <option value="">代码目录（构建与收集都以此为准）</option>
                  <option v-for="m in modules" :key="m.modulePath" :value="m.modulePath">{{ m.moduleName }} — {{ m.modulePath }}</option>
                </select>
                <span class="text-xs text-base-content/40">不选即用代码目录；手动填写相对路径（如 ./src/main）</span>
                <input v-model="draft.parentBuildPath" class="input input-bordered w-full bg-base-200 font-mono" placeholder="留空=代码目录，或填如 ./SRC/mall/seller-api" />

                <label class="block mb-1.5 mt-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">产物目录 <span class="text-xs font-normal text-base-content/40 normal-case tracking-normal ml-1">（可选，相对代码目录）</span></label>
                <input v-model="draft.outputPath" class="input input-bordered w-full bg-base-200 font-mono" :placeholder="draft.buildTool === 'maven' ? '如 mall-server/target（jar 所在目录；父统一构建必填）' : '如 build/h5、dist；留空自动检测'" />
                <span class="text-xs text-base-content/40">产物目录与构建目录相互独立：前端构建产物输出目录（如 build/h5）；maven 父统一构建在聚合根执行、产物在子模块 target（如 mall-server/target）。构建目录留空即用代码目录</span>

                <!-- 单体模式同样支持 lib 分离与过滤规则（maven 时） -->
                <label v-if="draft.buildTool === 'maven'" class="flex items-center gap-2 select-none cursor-pointer text-sm mt-1">
                  <input v-model="libSeparate" type="checkbox" class="toggle toggle-primary toggle-sm" />
                  <span>Jar/Lib 分离</span>
                </label>
                <div v-if="draft.buildTool === 'maven' && libSeparate">
                  <label class="block mb-0.5 mt-0.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">lib 过滤规则 <span class="text-xs font-normal text-base-content/40 normal-case tracking-normal ml-1">（每行一个通配模式，仅打包匹配的依赖，留空=全部）</span></label>
                  <textarea v-model="draft.libFilterRules" class="textarea textarea-bordered w-full bg-base-200 text-xs font-mono resize-y leading-relaxed" rows="2" placeholder="*.jar&#10;spring-*.jar" />
                </div>
              </div>
            </div>
          </div>
          <div class="flex items-start gap-2 px-3 py-2.5 rounded-lg bg-primary/5 border border-primary/15 text-xs text-base-content/70">
            <SvgIcon name="lightbulb" :size="14" class="shrink-0 mt-0.5" />
            <span>构建工具路径（Maven/JDK/Node 等）会自动检测填充，创建后在「构建配置」分组中可查看和修改</span>
          </div>
        </div>

        <!-- Step 3: 部署目标 -->
        <div v-else-if="step === 2" class="flex flex-col gap-5">
          <div class="wizard-grid flex flex-col gap-y-3 md:grid md:grid-cols-2 md:gap-x-5 md:gap-y-4">
            <div class="col-span-2">
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">目标服务器 <span class="text-error normal-case tracking-normal">*</span></label>
              <GroupedServerSelector :servers="servers" :groups="serverGroups" v-model="selectedServerIds" mode="multi" />
              <span class="block text-xs text-base-content/60 mt-1.5">已选 {{ selectedServerIds.length }} 台，部署时按顺序逐台上传</span>
            </div>
            <div class="col-span-2">
              <label class="block mb-1.5 text-xs font-medium text-base-content/60 uppercase tracking-wider">部署路径 <span class="text-error normal-case tracking-normal">*</span></label>
              <input v-model="draft.deployPath" @input="userEditedDeployPath = true" class="input input-bordered w-full bg-base-200 font-mono" :placeholder="suggestedDeployPath" />
              <span class="block text-xs text-base-content/60 mt-1.5">{{ draft.buildTool === 'maven' ? '如 /opt/apphome' : '如 /home/nginxWebUI/ui' }}；多模块各子目录在其下增量拼接</span>
            </div>
          </div>
          <div class="flex items-start gap-2 px-3 py-2.5 rounded-lg bg-primary/5 border border-primary/15 text-xs text-base-content/70">
            <SvgIcon name="lightbulb" :size="14" class="shrink-0 mt-0.5" />
            <span>增量上传默认开启：只传输变更文件；健康检查与失败自动回滚可在创建后于「部署保障」分组配置</span>
          </div>
        </div>

        <!-- Step 4: 确认创建 -->
        <div v-else class="flex flex-col gap-5">
          <div class="text-sm font-semibold text-base-content mb-1">确认配置摘要</div>
          <div class="border border-base-content/10 rounded-xl overflow-hidden text-sm">
            <div class="grid grid-cols-[130px_1fr]">
              <template v-for="row in summaryRows" :key="row.label">
                <div class="px-4 py-3 bg-base-200 text-base-content/60 border-b border-base-content/5">{{ row.label }}</div>
                <div class="px-4 py-3 text-base-content border-b border-base-content/5 break-all">{{ row.value || '—' }}</div>
              </template>
            </div>
          </div>
          <div v-if="missingKeys.length" class="px-3 py-2.5 rounded-lg bg-amber-500/10 border border-amber-500/20 text-xs text-amber-600">
            <span class="font-semibold">以下必填项缺失：</span>{{ missingKeys.join('、') }}
          </div>

          <!-- 高级设置：多环境 / 部署保障（涵盖旧分组表单字段） -->
          <div class="border border-base-content/10 rounded-xl overflow-hidden">
            <div class="flex items-center gap-2 px-4 py-3 cursor-pointer select-none hover:bg-base-200/50 transition-colors" @click="showAdvanced = !showAdvanced">
              <SvgIcon name="chevronDown" :size="15" class="transition-transform duration-200 text-base-content/60 flex-shrink-0" :class="{ '-rotate-90': !showAdvanced }" />
              <SvgIcon name="sliders" :size="15" class="text-primary flex-shrink-0" />
              <span class="text-sm font-semibold text-base-content">高级设置</span>
              <span class="ml-auto text-[10px] text-base-content/50" v-if="!showAdvanced">{{ draft.environments.length }} 个多环境{{ draft.healthCheckUrl ? ' · 健康检查' : '' }} {{ draft.incrementalUpload ? ' · 增量上传' : '' }}</span>
            </div>

            <div v-show="showAdvanced" class="border-t border-base-content/10 px-5 py-5 flex flex-col gap-5">
              <!-- 多环境部署 -->
              <div>
                <div class="flex items-center justify-between mb-2">
                  <span class="text-xs font-semibold text-base-content/70 uppercase tracking-wider">多环境部署</span>
                  <button class="btn btn-ghost btn-xs" @click="addEnv"><SvgIcon name="plus" :size="12" /> 添加环境</button>
                </div>
                <p class="m-0 mb-2 text-xs text-base-content/50">一套构建 + 多套部署目标（路径 / 环境变量 / 健康检查），不配置则仅使用全局部署路径。</p>
                <div v-for="(env, i) in draft.environments" :key="i" class="border border-base-content/10 rounded-xl overflow-hidden mb-2">
                  <div class="flex items-center gap-2 px-3 py-2.5 bg-base-200/50 border-b border-base-content/5">
                    <input v-model="env.name" class="input input-bordered bg-base-100 text-sm flex-1 min-w-0" placeholder="环境名，如 测试环境" />
                    <button @click="removeEnv(i)" class="btn btn-ghost btn-sm btn-square text-error hover:bg-error/10" title="删除环境"><SvgIcon name="x" :size="13" /></button>
                  </div>
                  <div class="wizard-grid grid grid-cols-2 gap-3 px-3 py-3">
                    <div>
                      <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">部署路径</label>
                      <input v-model="env.deployPath" class="input input-bordered w-full bg-base-200 text-sm font-mono" placeholder="/opt/app-test" />
                    </div>
                    <div>
                      <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">健康检查 URL</label>
                      <input v-model="env.healthCheckUrl" class="input input-bordered w-full bg-base-200 text-sm font-mono" placeholder="http://test.example.com/health（可留空）" />
                    </div>
                    <div>
                      <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">健康检查超时（秒）</label>
                      <input v-model.number="env.healthCheckTimeout" type="number" min="1" class="input input-bordered w-full bg-base-200 text-sm" />
                    </div>
                    <div>
                      <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">失败重试次数</label>
                      <input v-model.number="env.healthCheckRetries" type="number" min="1" class="input input-bordered w-full bg-base-200 text-sm" />
                    </div>
                  </div>
                  <div class="px-3 pb-3">
                    <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">环境变量（每行 KEY=VALUE）</label>
                    <textarea v-model="env.envVars" class="textarea textarea-bordered w-full bg-base-200 text-xs font-mono resize-y leading-relaxed" rows="2" placeholder="NODE_ENV=production&#10;VITE_API_BASE=https://api.example.com" />
                  </div>
                </div>
                <div v-if="draft.environments.length" class="px-3 py-2 rounded-lg bg-base-200/60 text-xs text-base-content/50">多环境会覆盖全局部署路径；服务器沿用上一步所选的目标服务器，可在创建后于「多环境部署」分组调整为每环境独立服务器。</div>
              </div>

              <!-- 部署保障 -->
              <div class="border-t border-base-content/10 pt-4">
                <div class="text-xs font-semibold text-base-content/70 uppercase tracking-wider mb-2">部署保障</div>
                <div class="flex flex-wrap gap-4">
                  <label class="flex items-center gap-2 select-none cursor-pointer text-sm">
                    <input v-model="draft.incrementalUpload" type="checkbox" class="toggle toggle-primary toggle-sm" />
                    <span>增量上传</span>
                  </label>
                  <label class="flex items-center gap-2 select-none cursor-pointer text-sm">
                    <input v-model="draft.requiresApproval" type="checkbox" class="toggle toggle-warning toggle-sm" />
                    <span>部署需审核</span>
                  </label>
                </div>
                <div class="grid grid-cols-[2fr_1fr_1fr] gap-3 mt-3">
                  <div>
                    <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">健康检查 URL（全局）</label>
                    <input v-model="draft.healthCheckUrl" class="input input-bordered w-full bg-base-200 text-sm font-mono" placeholder="留空跳过健康检查" />
                  </div>
                  <div>
                    <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">超时（秒）</label>
                    <input v-model.number="draft.healthCheckTimeout" type="number" min="1" class="input input-bordered w-full bg-base-200 text-sm" title="单次探测超时（秒）" />
                  </div>
                  <div>
                    <label class="block mb-1 text-xs font-medium text-base-content/60 uppercase tracking-wider">重试次数</label>
                    <input v-model.number="draft.healthCheckRetries" type="number" min="1" class="input input-bordered w-full bg-base-200 text-sm" title="失败重试次数" />
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Footer buttons -->
      <div class="flex items-center justify-between mt-5">
        <button class="btn btn-ghost" :disabled="step === 0" @click="step--">
          <SvgIcon name="chevronLeft" :size="14" /> 上一步
        </button>
        <div class="flex gap-2">
          <button v-if="step < steps.length - 1" class="btn btn-primary" :disabled="!stepValid" @click="step++">
            下一步 <SvgIcon name="chevronRight" :size="14" />
          </button>
          <button v-else class="btn btn-primary" :disabled="!allValid || creating" @click="finish">
            <span v-if="creating" class="loading loading-spinner loading-xs" />
            <SvgIcon v-else name="check" :size="14" />
            {{ creating ? (editing ? '保存中...' : '创建中...') : (editing ? '保存修改' : '创建配置') }}
          </button>
        </div>
      </div>
    </div>

    <!-- 切换仓库确认弹窗：编辑已保存配置时换仓库会替换原有模块，属不可逆操作，必须先确认 -->
    <div v-if="repoSwitchConfirm.show"
      class="fixed inset-0 bg-black/60 flex items-center justify-center z-[10000]"
      @click.self="cancelRepoSwitch">
      <div class="bg-base-200 border border-base-content/10 rounded-xl p-6 w-[440px] max-w-[92vw] shadow-[0_20px_60px_rgba(0,0,0,0.5)]">
        <h4 class="m-0 mb-3 text-base text-base-content flex items-center gap-2">
          <SvgIcon name="alertTriangle" :size="18" class="text-warning" />
          确认切换 Git 仓库？
        </h4>
        <p class="m-0 mb-2 text-sm text-base-content/80 leading-relaxed">
          由 <span class="font-semibold">{{ repoSwitchConfirm.fromName }}</span>
          切换到 <span class="font-semibold">{{ repoSwitchConfirm.toName }}</span>。
        </p>
        <p class="m-0 mb-4 text-sm text-base-content/70 leading-relaxed">
          新仓库的代码目录与分支将重新扫描；当前配置下已保存的
          <span class="font-semibold text-warning">{{ repoSwitchConfirm.moduleCount }} 个部署模块</span>
          将被替换（<span class="text-base-content/60">保存后生效，不可撤销</span>）。
        </p>
        <div class="flex justify-end gap-2">
          <button class="btn btn-ghost" @click="cancelRepoSwitch">保留原仓库</button>
          <button class="btn btn-warning" @click="confirmRepoSwitch">确认切换</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, reactive, computed, watch, nextTick } from 'vue'
import { useRouter } from 'vue-router'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import GroupedServerSelector from '../server/GroupedServerSelector.vue'
import DeployModeSelector from './DeployModeSelector.vue'
import { getTauriAPI } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'
import { normalizeModuleList, pathBase, stripLocalPrefix } from './moduleNormalize'
import { BUILD_MODE_OPTIONS, normalizeBuildMode, repoDirName } from './buildMode'
import type { Server } from '../../types'

interface GitRepoEntry { id: string; name: string; path?: string; branch?: string }
interface ServerGroupEntry { id: string; name: string; color: string; parentId: string | null }
interface BuildToolOption { key: string; name: string; icon: string; version?: string; available: boolean }
interface ModuleItem {
  moduleName: string; modulePath: string; checked: boolean
  deployPath?: string
  buildPath?: string
  outputPath?: string
  buildCommand?: string
  artifactName?: string
  artifactType?: string
  libFilterRules?: string
  buildTool?: string
  src?: Record<string, unknown>
}

/// 模块远程子目录规范化：若填了完整路径且以全局部署路径开头，剥掉前缀只存子目录名；
/// 否则原样返回（相对子路径）。避免把全路径存进模块 deployPath。
function normalizeModuleDeployPath(path: string, globalDeployPath: string): string {
  const p = (path || '').trim()
  const g = (globalDeployPath || '').trim()
  if (!p || !g) { return p }
  if (p === g) { return '' }
  if (p.startsWith(g + '/')) { return p.slice(g.length + 1) }
  return p
}

const props = defineProps<{
  gitRepos: GitRepoEntry[]
  groups: string[]
  servers: Server[]
  serverGroups: ServerGroupEntry[]
  buildTools: BuildToolOption[]
  /** 检测到的工具默认路径（mavenHome/nodeHome/npmHome...），新建/空字段时自动回填；未检测完为空对象 */
  defaultPaths?: Record<string, string>
  /** 编辑模式：传入已存在配置预填，complete 时 payload 携带 id 走更新逻辑 */
  initial?: Record<string, unknown> | null
}>()

const emit = defineEmits<{
  complete: [payload: Record<string, unknown>]
  cancel: []
  /** 编辑模式下跳转原「高级设置」分组表单（改高级字段） */
  openAdvanced: []
  /** 向导内新建分组：把名称交给父级登记（父级持有 groups 数据源） */
  'create-group': [name: string]
}>()

// 是否编辑模式（存在 id 即编辑）
const editing = computed(() => !!props.initial?.id)

const router = useRouter()
const toast = useToast()

/** 跳转到「前置资源」页面（添加 Git 仓库 / 服务器），新手引导用 */
function goAdd(path: string) {
  router.push(path)
}

const steps = [
  { key: 'project', title: '项目与分支' },
  { key: 'build', title: '构建配置' },
  { key: 'deploy', title: '部署目标' },
  { key: 'confirm', title: '确认创建' },
]

const step = ref(0)
const creating = ref(false)
const branches = ref<string[]>([])
const loadingBranches = ref(false)
const selectedServerIds = ref<string[]>([])

const draft = reactive({
  name: '',
  gitRepoId: '',
  groupName: '未分组',
  deployBranch: 'main',
  buildTool: '',
  mavenProfile: 'prod',
  npmScript: 'build',
  npmCustomScript: '',
  restartScript: './restart.sh',
  deployPath: '',
  // 实际代码目录（可能不在 git 仓库根目录，如 src/xxx 子模块），用于扫描识别构建工具与模块
  localPath: '',
  // 构建方式：'local' 用本地目录 / 'git_clone' 克隆到 cicd-workspace。
  // 存量库里有 single/maven/空串等历史值，一律经 normalizeBuildMode 收敛成两态。
  buildMode: normalizeBuildMode('') as string,
  // ── 高级配置（涵盖旧分组表单全部字段）──
  repoUrl: '',
  mavenHome: '',
  javaHome: '',
  nodeHome: '',
  mavenSettings: '',
  parentBuildPath: '',
  // 前端单体部署的产物输出目录（相对代码目录，如 build/h5）
  outputPath: '',
  // 单产物（单体）部署的 lib 分离过滤规则（每行一个通配模式）
  libFilterRules: '',
  buildCommand: '',
  incrementalUpload: true,
  requiresApproval: false,
  healthCheckUrl: '',
  healthCheckTimeout: 30,
  healthCheckRetries: 2,
  // 多环境部署：一套构建 + 多套部署目标
  environments: [] as {
    name: string; deployPath: string; servers: { serverId: string; label?: string; deployDir: string }[];
    envVars: string; healthCheckUrl: string; healthCheckTimeout: number; healthCheckRetries: number;
  }[],
})
// 高级设置折叠面板是否展开
const showAdvanced = ref(false)

/**
 * 向导内「新建分组」：就地展开输入行，确认后写入 draft 并通知父级登记。
 * 不走父级的分组对话框——那样新分组无法自动回填到本组件的 draft.groupName。
 */
const creatingGroup = ref(false)
const newGroupName = ref('')
const groupError = ref('')
const newGroupInputRef = ref<HTMLInputElement | null>(null)

function startCreateGroup() {
  creatingGroup.value = true
  newGroupName.value = ''
  groupError.value = ''
  nextTick(() => newGroupInputRef.value?.focus())
}

function cancelCreateGroup() {
  creatingGroup.value = false
  newGroupName.value = ''
  groupError.value = ''
}

function confirmCreateGroup() {
  const name = newGroupName.value.trim()
  if (!name) { groupError.value = '请输入分组名称'; return }
  if (name === '未分组') { groupError.value = '「未分组」是内置分组，请换一个名称'; return }
  if (props.groups.includes(name)) { groupError.value = `分组「${name}」已存在`; return }
  draft.groupName = name
  emit('create-group', name)
  cancelCreateGroup()
}



// ── 仓库切换相关状态（必须在 prefillFromInitial 的 immediate watch 之前声明，否则 TDZ 崩溃）──
/** 用户是否手动选过实际代码目录：选过后换仓库不再用仓库默认路径覆盖它 */
const userPickedLocalDir = ref(false)
/** 最近一次项目扫描结果（构建工具/模块/推荐路径等） */
const scanned = ref<Record<string, unknown>>({})
const scanningProj = ref(false)
/** 最近处理过的仓库 id：onRepoChange 有 @change 与 watch 两个触发源，靠它去重防双跑 */
let _lastHandledRepoId = ''
/** 用户是否手动改过部署路径：改过后不再被扫描推荐值覆盖（换仓库时会重置） */
const userEditedDeployPath = ref(false)
/** 换仓库确认弹窗状态（编辑已保存配置时换仓库会替换模块，需二次确认） */
const repoSwitchConfirm = ref({
  show: false,
  pendingId: '',
  fromName: '',
  toName: '',
  moduleCount: 0,
})
/** 是否已按项目结构给出过部署模式建议（只建议一次，之后完全由用户控制） */
const deployModeSuggested = ref(false)

// 多环境：添加 / 删除一个环境（服务器沿用全局勾选，回落为空以继承部署目标）
function addEnv() {
  draft.environments.push({
    name: `环境 ${draft.environments.length + 1}`,
    deployPath: '',
    servers: [],
    envVars: '',
    healthCheckUrl: '',
    healthCheckTimeout: 30,
    healthCheckRetries: 2,
  })
}
function removeEnv(i: number) { draft.environments.splice(i, 1); }

// 部署模式（共享组件 v-model）：单体部署（parentBuildMode=true，打包单jar）/ 多模块部署（false，逐模块独立构建）
const monolithMode = ref(true)
// 是否启用 jar 与 lib 分离（两种部署模式均可选，是模式下的能力项不是独立模式）
const libSeparate = ref(true)

// npm 构建脚本下拉选项：项目 package.json scripts 中以 build 开头的脚本（build/build:h5/build:prod...）
const npmScriptOptions = computed<string[]>(() => {
  const names = (scanned.value.npmScripts as string[] | undefined) || []
  const builds = names.filter(n => n === 'build' || n.startsWith('build'))
  return builds.length ? builds : ['build']
})

// 多模块：扫描识别出 moduleNames 后生成的勾选列表；无多模块则为空数组
const modules = ref<ModuleItem[]>([])

// 模块远程路径展开控制
const expandedModuleIdx = ref<number | null>(null)
function toggleModuleExpand(idx: number) {
  expandedModuleIdx.value = expandedModuleIdx.value === idx ? null : idx
}

/// 是否 maven 模块：模块行显式选 maven，或继承全局构建工具且全局为 maven。
/// maven 多模块构建路径统一在模块目录，仅产物路径不同，因此隐藏构建目录/构建命令（产物字段不变）。
function isMavenModule(m: ModuleItem): boolean {
  const tool = m.buildTool || draft.buildTool
  return tool === 'maven'
}

// 全局关闭「Jar/Lib 分离」时：产物类型选项隐藏 jar + lib，已选 jar-plus-lib 的模块自动降级为 jar，
// 避免用户必须逐个模块手动改产物类型（后端 lib 分离仅对 maven 生效，非 maven 传值无损）。
function downgradeLibModules() {
  for (const m of modules.value) {
    if (m.artifactType === 'jar-plus-lib') {
      m.artifactType = 'jar'
    }
  }
}
watch(libSeparate, (v) => {
  if (!v) {
    downgradeLibModules()
  }
})

// ── 编辑模式：从已有配置预填向导 ──
function prefillFromInitial() {
  const c = props.initial
  if (!c) {return;}
  // 打开的是已存配置：已有 localPath 是用户当初的选择结果，视为「已手动指定」，
  // 避免后续 watch 触发的 onRepoChange 用仓库默认路径把它覆盖掉
  userPickedLocalDir.value = !!c.localPath
  // 已存配置的部署路径是用户当初的设定，视为「已手动指定」，不被扫描推荐值覆盖
  userEditedDeployPath.value = !!c.deployPath
  // 建立「当前生效仓库」基线：既是去重依据，也是取消换仓库时的回退目标
  _lastHandledRepoId = (c.gitRepoId as string) || ''
  repoSwitchConfirm.value = { ...repoSwitchConfirm.value, fromName: props.gitRepos.find(r => r.id === c.gitRepoId)?.name || '' }
  // 编辑已有配置：部署模式来自库中记录，不再自动建议（用户可能已改过）
  deployModeSuggested.value = true
  draft.name = (c.name as string) || ''
  draft.gitRepoId = (c.gitRepoId as string) || ''
  draft.groupName = (c.groupName as string) || '未分组'
  draft.deployBranch = (c.deployBranch as string) || 'main'
  draft.buildTool = (c.buildTool as string) || ''
  draft.mavenProfile = (c.mavenProfile as string) || 'prod'
  draft.npmScript = (c.npmScript as string) || 'build'
  draft.npmCustomScript = (c.npmCustomScript as string) || ''
  // 存量配置的构建脚本可能存在模块行 buildCommand（"npm run build:h5:staging"），
  // 配置级为默认值（npmScript='build' 且无自定义脚本）时回填真实脚本，避免编辑保存后命令退化
  if (draft.npmScript === 'build' && !draft.npmCustomScript) {
    const mods = Array.isArray(c.modules) ? (c.modules as { buildCommand?: string; enabled?: boolean }[]) : []
    const modCmd = mods.find(m => m.enabled !== false && m.buildCommand)?.buildCommand?.trim()
    if (modCmd) {
      // 剥包管理器前缀并截掉尾部参数（如 "pnpm build --mode test" → "build"）
      const script = modCmd
        .replace(/^(npm run|npx|pnpm run|pnpm|yarn|npm)\s+/, '')
        .split(/\s+/)[0]
        .trim()
      if (script && script !== 'build') { draft.npmScript = script }
    }
  }
  draft.restartScript = (c.restartScript as string) || './restart.sh'
  draft.deployPath = (c.deployPath as string) || ''
  draft.localPath = (c.localPath as string) || ''
  // 构建方式：历史值（single / maven / 空串）一律收敛成 local，避免「没选过却被送进 cicd-workspace」
  draft.buildMode = normalizeBuildMode(c.buildMode)
  // ── 高级配置回填（涵盖旧分组表单全部字段）──
  draft.repoUrl = (c.repoUrl as string) || ''
  draft.mavenHome = (c.mavenHome as string) || ''
  draft.javaHome = (c.javaHome as string) || ''
  draft.nodeHome = (c.nodeHome as string) || ''
  draft.mavenSettings = (c.mavenSettings as string) || ''
  draft.parentBuildPath = (c.parentBuildPath as string) || (c.buildPath as string) || ''
  // 存量配置可能只填过配置级 buildPath（单构建目录，UI 无入口）：编辑时回填到主模块/构建目录展示，
  // 避免黑箱字段看不到也改不了（保存即迁移为 parentBuildPath）
  draft.outputPath = (c.outputPath as string) || ''
  draft.libFilterRules = (c.libFilterRules as string) || ''
  draft.buildCommand = (c.buildCommand as string) || ''
  draft.incrementalUpload = (c.incrementalUpload as boolean) ?? true
  draft.requiresApproval = !!c.requiresApproval
  draft.healthCheckUrl = (c.healthCheckUrl as string) || ''
  draft.healthCheckTimeout = (c.healthCheckTimeout as number) ?? 30
  draft.healthCheckRetries = (c.healthCheckRetries as number) ?? 2
  // 多环境：config.environments 为 JSON 字符串或数组
  const envs = c.environments
  if (typeof envs === 'string' && envs) {
    try { draft.environments = JSON.parse(envs); } catch {/* 忽略 */}
  } else if (Array.isArray(envs)) {
    draft.environments = envs;
  }
  // 部署模式：parentBuildMode=true 单体；false 多模块
  monolithMode.value = (c.parentBuildMode as boolean) ?? true
  // Jar/Lib 分离：非多模块项目不可见，保留原值
  libSeparate.value = (c.libSeparate as boolean) ?? true
  // 服务器：servers 为 JSON 字符串
  if (typeof c.servers === 'string' && c.servers) {
    try {
      const parsed = JSON.parse(c.servers)
      if (Array.isArray(parsed)) { selectedServerIds.value = parsed.map((s: { serverId?: string }) => s.serverId).filter((v: string | undefined): v is string => !!v); }
    } catch {/* 忽略 */}
  } else if (Array.isArray(c.servers)) {
    selectedServerIds.value = (c.servers as { serverId?: string }[]).map(s => s.serverId).filter((v: string | undefined): v is string => !!v);
  }
  // 模块：已有模块作为勾选列表（默认按 enabled 勾选）；deployPath 默认取模块名（增量子路径）
  const initialMods = Array.isArray(c.modules) ? (c.modules as { moduleName?: string; modulePath?: string; enabled?: boolean }[]) : []
  if (initialMods.length) {
    modules.value = initialMods.map(m => ({
      moduleName: m.moduleName || '',
      modulePath: m.modulePath || m.moduleName || '',
      checked: m.enabled !== false,
      src: { ...m },
      deployPath: (m as { deployPath?: string }).deployPath || m.moduleName || '',
      buildPath: (m as { buildPath?: string }).buildPath || '',
      outputPath: (m as { outputPath?: string }).outputPath || '',
      buildCommand: (m as { buildCommand?: string }).buildCommand || '',
      artifactName: (m as { artifactName?: string }).artifactName || '',
      artifactType: (m as { artifactType?: string }).artifactType || '',
      libFilterRules: (m as { libFilterRules?: string }).libFilterRules || '',
      buildTool: (m as { buildTool?: string }).buildTool || '',
    }))
    normalizeModuleRows()
  }
  // 编辑旧配置：lib 分离已关闭但模块残留 jar-plus-lib 时同步降级，与 watch(libSeparate) 行为一致
  if (!libSeparate.value) {
    downgradeLibModules()
  }
}
// 编辑模式进入时预填
watch(() => props.initial, (v) => { if (v?.id) { prefillFromInitial(); } }, { immediate: true })

// 编辑模式 prefill 设置 gitRepoId 时，gitRepoId 的 watch 可能尚未注册（组件初始化顺序），
// 这里等仓库列表就绪后兜底触发一次；onRepoChange 内部按仓库 id 去重，不会重复扫描。
watch(() => props.gitRepos, (repos) => {
  if (repos.length && draft.gitRepoId) {
    onRepoChange();
  }
}, { immediate: true })

// gitRepoId 变化兜底：@change 已处理用户主动切换（会把 _lastHandledRepoId 置位），
// 这里只负责「非用户交互」导致的变更（如 prefill、父组件改 props），靠 id 去重避免双跑。
watch(() => draft.gitRepoId, (id) => { if (id) { onRepoChange() } })

// 默认选中第一个可用构建工具
watch(() => props.buildTools, (tools) => {
  if (!draft.buildTool) {
    const first = tools.find(t => t.available)
    if (first) { draft.buildTool = first.key }
  }
}, { immediate: true })

// 检测到工具默认路径后回填（仅当用户未手动填过；placeholder 宣传「自动检测」就必须真的填进去）。
// 默认路径到位 或（用户切换构建工具从而暴露对应路径输入框）都会触发，确保切换到哪类工具就补哪类路径。
function applyDetectedPaths() {
  const p = props.defaultPaths || {};
  if (draft.buildTool === 'maven') {
    if (!draft.mavenHome && p.mavenHome) { draft.mavenHome = p.mavenHome; }
    if (!draft.javaHome && p.javaHome) { draft.javaHome = p.javaHome; }
  } else if (['npm', 'pnpm', 'yarn'].includes(draft.buildTool)) {
    if (!draft.nodeHome && p.nodeHome) { draft.nodeHome = p.nodeHome; }
  }
  // 未显式选择工具但检测到 maven 时，兜底填 mavenHome（新建首屏默认即 maven 场景）
  if (!draft.mavenHome && p.mavenHome && !draft.gitRepoId) { draft.mavenHome = p.mavenHome; }
}
watch(() => props.defaultPaths, applyDetectedPaths, { deep: true, immediate: true })
watch(() => draft.buildTool, applyDetectedPaths)

// 选中仓库后自动填充名称/分支并加载分支列表。
// 触发源有两个（@change 与 watch(gitRepoId)），用 _lastHandledRepoId（声明见上方共享状态区）去重，
// 避免同一次选择把 scanProject/loadBranches 并发跑两遍、结果互相覆盖。

/**
 * 仓库切换处理。
 * @param opts.userInitiated 用户主动在下拉框里改选（区别于编辑模式回填/首屏初始化）：
 *   主动切换意味着这是一个新项目，上一仓库的扫描产物（模块列表、分支、代码目录、名称）
 *   全部作废，必须重置；否则会残留旧仓库模块并被部署到错误目录。
 */
async function onRepoChange(opts: { userInitiated?: boolean } = {}) {
  const id = draft.gitRepoId
  const userInitiated = opts.userInitiated === true
  if (!id) {
    // 清空选择：派生数据一律清掉，避免留下「无仓库却有旧仓库名称/路径」的孤儿状态
    // （中途保存会存下脏数据）。仅新建模式清 name，编辑模式保留用户已存的配置名。
    resetRepoDerivedState()
    if (!editing.value) {
      draft.name = ''
      draft.localPath = ''
      draft.deployBranch = 'main'
    }
    _lastHandledRepoId = ''
    return
  }
  // 用户主动触发（下拉改选 / 点「按仓库重定位」）时忽略去重：
  // 存量配置的 localPath 可能是历史错值，重选同一个仓库也应能把它纠正回来
  if (!userInitiated && id === _lastHandledRepoId) {return;}
  // 已有挂起的确认（用户改选后 @change 已弹窗）：不要再从 watch 路径直接落地，
  // 否则会绕过确认把 _lastHandledRepoId 覆盖掉，导致「取消」无法回退
  if (repoSwitchConfirm.value.show) {return;}

  const repo = props.gitRepos.find(r => r.id === id)
  if (!repo) {return;}

  // 编辑已保存配置 + 当前有模块 → 换仓库会替换模块，先弹确认。
  // 但「同一个仓库的重新对齐」不改变模块语义，无需确认。
  const isSameRepo = id === _lastHandledRepoId
  if (userInitiated && !isSameRepo && needsRepoSwitchConfirm()) {
    repoSwitchConfirm.value = {
      show: true,
      pendingId: id,
      fromName: repoSwitchConfirm.value.fromName,
      toName: repo.name,
      moduleCount: modules.value.length,
    }
    return;
  }
  await applyRepoChange(id, userInitiated)
}

/**
 * 「按当前 Git 仓库重新定位」：把本地代码目录重置为仓库根目录并重新扫描。
 *
 * 用途：存量配置的 localPath 可能是历史错值（如指向已不存在的工作区路径），
 * 或用户手动选过子目录后想回到仓库根。旧实现只 `scanProject(localPath)`，
 * 路径本身不会变，用户点「刷新」看不到任何效果。
 */
async function realignToRepo() {
  const repo = props.gitRepos.find(r => r.id === draft.gitRepoId)
  if (!repo?.path) {
    toast.error('当前 Git 仓库没有本地路径，无法定位代码目录');
    return;
  }
  // 用户明确要求回到仓库根：清掉「手动指定过子目录」的标记
  userPickedLocalDir.value = false;
  if (draft.localPath !== repo.path) {
    draft.localPath = repo.path;
    toast.info(`代码目录已重置为仓库根目录：${repo.path}`);
  }
  // 主动重定位视为「重新对准当前仓库」，与换仓库同样重置派生状态并强制重建
  resetRepoDerivedState();
  await loadBranches();
  await scanProject(draft.localPath, { force: true });
}

/** 真正落地仓库切换（确认弹窗通过后或无需确认时调用） */
async function applyRepoChange(id: string, userInitiated: boolean) {
  const repo = props.gitRepos.find(r => r.id === id)
  if (!repo) {return;}
  _lastHandledRepoId = id
  // 记录当前生效仓库名，供换仓库确认弹窗展示「从哪切到哪」
  repoSwitchConfirm.value = { ...repoSwitchConfirm.value, fromName: repo.name }

  if (userInitiated) {
    // 主动换仓库：整个项目语义变了，派生数据一律作废后重建
    resetRepoDerivedState()
  }

  if (!draft.name || userInitiated) {draft.name = repo.name;}
  if (repo.branch) {draft.deployBranch = repo.branch;}
  // 代码目录：用户主动指定仓库时无条件以仓库路径为准（纠正存量错值，
  // 如历史遗留的 /xxx/workspace/... 已不存在）；仅非主动场景才保护用户手动选的子目录
  if (userInitiated || !userPickedLocalDir.value || !draft.localPath) {
    draft.localPath = repo.path || '';
    userPickedLocalDir.value = false;
  }
  await loadBranches();
  await scanProject(draft.localPath, { force: userInitiated });
}

/** 是否需要为「换仓库」弹确认：编辑已保存配置、且当前有模块会被替换时才需要 */
function needsRepoSwitchConfirm(): boolean {
  return editing.value && modules.value.length > 0;
}

/** 确认切换：落地挂起的仓库变更 */
async function confirmRepoSwitch() {
  const pending = repoSwitchConfirm.value.pendingId
  repoSwitchConfirm.value = { ...repoSwitchConfirm.value, show: false, pendingId: '' }
  if (!pending) {return;}
  try {
    await applyRepoChange(pending, true)
    toast.success('已切换仓库，模块与分支已按新仓库重置')
  } catch (e) {
    // 切换失败（如分支加载/扫描异常）：已落地的部分保留，明确告知而非静默吞掉
    toast.error(`切换仓库失败：${e instanceof Error ? e.message : String(e)}`)
  }
}

/** 取消切换：把下拉框选择回退到当前生效的仓库 */
function cancelRepoSwitch() {
  const fallback = _lastHandledRepoId
  repoSwitchConfirm.value = { ...repoSwitchConfirm.value, show: false, pendingId: '' }
  if (fallback) {
    draft.gitRepoId = fallback
  }
}

/// 重置上一仓库遗留的派生状态：分支、模块、扫描结果、推荐部署路径。
/// 不清 name/localPath，由 onRepoChange 按场景决定是否覆盖。
/**
 * 重置与「上一个仓库」强绑定的派生状态：分支、模块勾选、扫描结果。
 *
 * **刻意不重置** `monolithMode`（部署模式）与 `libSeparate`（Jar/Lib 分离）：
 * 二者是用户的显式选择，换仓库/重定位后仍应保持。曾经在此处强行置为默认值，
 * 导致多模块项目在换仓库或点「重新定位」后被悄悄降级成单体部署。
 * 部署模式只在**扫描结果首次就绪**时按项目结构给出建议（见 autoSelectDeployMode）。
 */
function resetRepoDerivedState() {
  branches.value = [];
  modules.value = [];
  scanned.value = {};
  expandedModuleIdx.value = null;
  // 允许新仓库的推荐部署路径写入（旧仓库的值会随扫描结果被替换）
  userEditedDeployPath.value = false;
  draft.deployPath = '';
}

// 用户是否手动选过实际代码目录（选过后换仓库不再用仓库默认路径覆盖它）—— 声明见上方

// 手动选择实际代码目录（模块可能不在 git 仓库根目录，如 src/xxx），并重新扫描
async function pickLocalDir() {
  const { getTauriAPI } = await import('../../utils/tauri-api')
  try {
    // 对话框直接定位到当前仓库目录，避免从头翻目录
    const repo = props.gitRepos.find(r => r.id === draft.gitRepoId)
    const result = await getTauriAPI().showOpenDialogForDirs({
      defaultPath: draft.localPath || repo?.path || '',
    })
    const dir = result?.filePaths?.[0]
    if (dir) {
      draft.localPath = dir
      // 标记用户已手动指定代码目录：换仓库时不再用仓库默认路径把它覆盖掉
      userPickedLocalDir.value = true
      scanProject(dir, { force: true })
      // 未命名时用选中目录名兜底
      if (!draft.name) {
        const name = dir.split(/[\\/]/).filter(Boolean).pop() || ''
        draft.name = name
      }
    }
  } catch { /* 静默 */ }
}

async function loadBranches() {
  const repo = props.gitRepos.find(r => r.id === draft.gitRepoId)
  // 无仓库/无路径时清空而非静默 return：否则上一仓库的分支会一直残留在下拉框里
  if (!repo?.path) { branches.value = []; return; }
  loadingBranches.value = true;
  // 先清空：请求期间下拉框不应继续展示旧仓库分支
  branches.value = [];
  try {
    const result = await getTauriAPI().getGitBranches(repo.path);
    branches.value = (result?.branches || result || []).map((b: unknown) => typeof b === 'string' ? b : (b as { name: string }).name);
  } catch { branches.value = []; }
  finally { loadingBranches.value = false; }
}

// 扫描项目自动识别构建工具与推荐部署路径；多模块项目同时识别子模块

/**
 * 扫描项目目录并回填识别结果。
 * @param opts.force true=强制用扫描结果重建模块列表（用户主动换仓库/换目录时），
 *   false/省略=编辑模式下已有模块时保留（避免打开配置就被扫描结果覆盖掉用户配置）
 */
/** 规范化模块行（名字/路径前缀/重复行/父构建目录），实现见 moduleNormalize.ts */
function normalizeModuleRows(): void {
  modules.value = normalizeModuleList(modules.value, draft.localPath)
}

/** 模块实际构建目录（展示用）：绝对路径原样，相对路径拼 localPath */
function moduleEffectiveDir(m: ModuleItem): string {
  const base = String(m.buildPath || m.modulePath || '').replace(/^(\.\/)+/, '').trim()
  const local = String(draft.localPath || '').replace(/\/+$/, '')
  if (!base) {return local || '（代码目录）'}
  if (base.startsWith('/') || /^[A-Za-z]:\//.test(base)) {return base}
  return local ? `${local}/${base}` : base
}

/** 本地代码目录改为可编辑后，失焦/回车时重新扫描 */
async function onLocalPathEdited(): Promise<void> {
  const path = String(draft.localPath || '').trim()
  if (!path) {return}
  userPickedLocalDir.value = true
  await scanProject(path, { force: true })
}

async function scanProject(path: string, opts: { force?: boolean } = {}) {
  if (!path) {return;}
  scanningProj.value = true;
  try {
    const result = await getTauriAPI().scanProject(path);
    if (!result || typeof result !== 'object') {return;}
    const r = result as Record<string, unknown>;
    scanned.value = r;
    if (r.buildTool) {draft.buildTool = r.buildTool as string;}
    if (r.currentBranch && !branches.value.length) {draft.deployBranch = r.currentBranch as string;}
    if (r.recommendedScript) {draft.npmScript = r.recommendedScript as string;}
    // 单模块仓库：清掉上一仓库遗留的多模块勾选列表（否则会残留旧模块并部署到错误目录）
    const isMulti = !!r.isMultiModule && Array.isArray(r.moduleNames) && (r.moduleNames as string[]).length > 0;
    if (!isMulti) {
      if (opts.force || !editing.value) { modules.value = []; }
      scanned.value.isMultiModule = false;
      suggestDeployModeOnce(false);
      return;
    }
    const names = ((r.moduleNames as string[]) || []).filter(Boolean);
    const details = Array.isArray(r.modules)
      ? (r.modules as Array<{ name?: string; path?: string }>).filter(d => d && (d.path || d.name))
      : [];
    // 编辑模式且已回填已有模块时：保留已保存模块（含 src 元数据与勾选态），避免扫描覆盖；
    // 但用户主动换仓库时模块语义已变，必须重建
    if (editing.value && modules.value.length && !opts.force) {
      scanned.value.isMultiModule = true;
    } else {
      modules.value = (details.length ? details : names.map(n => ({ name: n, path: n }))).map(d => {
        const modulePath = stripLocalPrefix(d.path || d.name || '', draft.localPath);
        const moduleName = d.name || pathBase(modulePath);
        return {
          moduleName,
          modulePath,
          checked: true,
          deployPath: moduleName,
          buildPath: '', outputPath: '', buildCommand: '', artifactName: '',
          artifactType: '', libFilterRules: '', buildTool: '',
        };
      });
      scanned.value.isMultiModule = true;
    }
    normalizeModuleRows();
    suggestDeployModeOnce(isMulti);
  } finally { scanningProj.value = false; }
}

/**
 * 首次识别到项目结构时给出部署模式建议（仅一次，之后完全由用户控制）。
 * 编辑已有配置、或用户已手动选过部署模式时不动，避免覆盖用户意图。
 */
function suggestDeployModeOnce(isMulti: boolean) {
  if (deployModeSuggested.value) {return;}
  if (editing.value) { return; }
  deployModeSuggested.value = true;
  monolithMode.value = !isMulti;
}

const suggestedDeployPath = computed(() =>
  (scanned.value.suggestedDeployPath as string) || (draft.buildTool === 'maven' ? '/opt/apphome' : '/home/nginxWebUI/ui'))

// 扫描出推荐部署路径后自动填入（仅当用户未手动改过）。
// 注意：仅凭「deployPath 是否为空」判断不够——换仓库时它还带着上一仓库的值，
// 会让新仓库的推荐路径永远填不进来。用 userEditedDeployPath 显式记录用户是否手动改过。
watch(suggestedDeployPath, (p) => {
  if (p && !userEditedDeployPath.value) { draft.deployPath = p; }
}, { immediate: true })

const stepValid = computed(() => {
  if (step.value === 0) {return !!draft.gitRepoId && !!draft.name.trim();}
  if (step.value === 1) {return !!draft.buildTool;}
  if (step.value === 2) {return selectedServerIds.value.length > 0 && !!draft.deployPath.trim();}
  return true;
})

const missingKeys = computed(() => {
  const missing: string[] = [];
  if (!draft.gitRepoId) {missing.push('Git 仓库');}
  if (!draft.name.trim()) {missing.push('配置名称');}
  if (!draft.buildTool) {missing.push('构建工具');}
  if (!selectedServerIds.value.length) {missing.push('目标服务器');}
  if (!draft.deployPath.trim()) {missing.push('部署路径');}
  return missing;
})

const allValid = computed(() => missingKeys.value.length === 0)

const repoName = computed(() => props.gitRepos.find(r => r.id === draft.gitRepoId)?.name || '')

// ── 构建方式（buildMode）：克隆模式的真实落地目录预览 ──
// 数据目录不在编译期已知，必须运行时取；取不到就退回相对路径提示，绝不编一个假绝对路径。
const cicdDataDir = ref('')
watch(() => draft.buildMode, async (mode) => {
  if (mode !== 'git_clone' || cicdDataDir.value) {return;}
  try {
    const res = await getTauriAPI().getDataDir?.()
    const path = (res as { path?: string; data?: { path?: string } } | undefined)
    cicdDataDir.value = String(path?.path || path?.data?.path || '')
  } catch { /* 取不到就用相对提示，不阻塞表单 */ }
}, { immediate: true })

/** 克隆模式的仓库标识：优先远程地址（后端 get_repo_name 用的是 repoUrl），退回仓库本地路径 */
const cloneRepoKey = computed(() => {
  const repo = props.gitRepos.find(r => r.id === draft.gitRepoId)
  const remote = String(draft.repoUrl || (repo as { remote?: string } | undefined)?.remote || '')
  return remote || String(repo?.path || '')
})

/** 「构建会在 xxx 内进行」里的 xxx：与后端 cicd_workspace_dir()/get_repo_name 完全一致 */
const cloneDirPreview = computed(() => {
  const base = cicdDataDir.value.replace(/[\\/]+$/, '')
  const dir = repoDirName(cloneRepoKey.value)
  return base ? `${base}/cicd-workspace/${dir}` : `cicd-workspace/${dir}`
})
const serverNames = computed(() =>
  selectedServerIds.value.map(id => props.servers.find(s => s.id === id)?.name).filter(Boolean).join('、'))
// 已勾选要部署的模块
const selectedModules = computed(() => modules.value.filter(m => m.checked))
const isMultiModule = computed(() => modules.value.length > 0)
const moduleSummary = computed(() => selectedModules.value.map(m => m.moduleName).join('、'))

const summaryRows = computed(() => {
  const rows: { label: string; value: string }[] = [
    { label: '配置名称', value: draft.name },
    { label: 'Git 仓库', value: repoName.value },
    { label: '部署分支', value: draft.deployBranch },
    { label: '分组', value: draft.groupName },
    { label: '构建工具', value: props.buildTools.find(t => t.key === draft.buildTool)?.name || draft.buildTool },
    { label: '目标服务器', value: serverNames.value },
    { label: '部署路径', value: draft.deployPath },
  ];
  // 构建方式必须先于部署模式出现：用户最关心的是「会不会拷到 cicd-workspace」
  rows.push({ label: '构建方式', value: draft.buildMode === 'git_clone' ? '独立工作区构建' : '本地目录构建' });
  if (draft.buildMode === 'git_clone') {
    rows.push({ label: '工作区目录', value: cloneDirPreview.value });
  }
  // 部署模式、构建目录、Jar/Lib 分离始终展示（部署模式选择器不再因单/多模块而隐藏）
  rows.push({ label: '部署模式', value: monolithMode.value ? '单体部署' : '多模块部署' });
  rows.push({ label: '构建目录', value: draft.parentBuildPath || '代码目录' });
  rows.push({ label: 'Jar/Lib 分离', value: libSeparate.value ? '是' : '否' });
  if (!monolithMode.value) {
    rows.push({ label: '部署模块', value: moduleSummary.value || '—' });
  }
  return rows;
})

function goStep(i: number) {
  // 只允许回退或前进一步（前进需当前步校验通过）
  if (i <= step.value || (i === step.value + 1 && stepValid.value)) {step.value = i;}
}

async function finish() {
  if (!allValid.value || creating.value) {return;}
  normalizeModuleRows();
  creating.value = true;
  try {
    const serverEntries = selectedServerIds.value.map(id => {
      const s = props.servers.find(srv => srv.id === id)
      return { serverId: id, label: s?.name || '', deployDir: '' }
    })
    // 单体部署（monolithMode）：父模块统一构建，模块勾选列表不落库（产物为单个 jar）
    // 多模块部署：逐模块独立构建，各自部署独立目录
    // parentBuildPath 交由父组件决定（取 git 仓库根目录，指向父 POM）
    const monolith = monolithMode.value
    // 编辑模式：始终复用已有模块（含 src 原字段，仅调 enabled），避免单体模式下误删已有模块
    // 新建模式：单体部署不落模块列表；多模块仅落勾选出的模块
    const modPayload = editing
      ? modules.value.map(m => ({
          ...(m.src as Record<string, unknown>),
          moduleName: m.moduleName,
          modulePath: m.modulePath,
          enabled: m.checked,
          deployPath: normalizeModuleDeployPath(String(m.deployPath || (m.src as Record<string, unknown> | undefined)?.deployPath || ''), draft.deployPath),
          buildPath: m.buildPath || '',
          outputPath: m.outputPath || '',
          buildCommand: m.buildCommand || '',
          artifactName: m.artifactName || '',
          artifactType: m.artifactType || '',
          libFilterRules: m.libFilterRules || '',
          // 空串 = 继承配置级构建工具（后端已按「空串视为未指定」处理，否则会报
          // "不支持的构建工具: "，冒号后为空极难排查）
          buildTool: m.buildTool || '',
        }))
      : (monolith ? [] : selectedModules.value.map(m => ({
          moduleName: m.moduleName,
          modulePath: m.modulePath,
          enabled: m.checked,
          deployPath: normalizeModuleDeployPath(m.deployPath || '', draft.deployPath),
          buildPath: m.buildPath || '',
          outputPath: m.outputPath || '',
          buildCommand: m.buildCommand || '',
          artifactName: m.artifactName || '',
          artifactType: m.artifactType || '',
          libFilterRules: m.libFilterRules || '',
          buildTool: m.buildTool || '',
        })))
    emit('complete', {
      ...draft,
      // 显式带上归一化后的构建方式：draft 里已收敛，这里再兜一次防止
      // 「编辑时没动过下拉」把历史值（single/maven）原样写回库里
      buildMode: normalizeBuildMode(draft.buildMode),
      id: (props.initial as Record<string, unknown> | null)?.id ?? null,
      servers: serverEntries,
      parentBuildMode: monolith,
      parentBuildPath: draft.parentBuildPath || '',
      outputPath: draft.outputPath || '',
      // lib 分离：多模块在 DeployModeSelector 勾选、单体 maven 在面板内勾选；后端仅 maven 生效
      libSeparate: libSeparate.value,
      libFilterRules: draft.libFilterRules || '',
      modules: modPayload,
    })
  } finally {
    creating.value = false;
  }
}
</script>

<style scoped>
@media (max-width: 767.9px) {
  .wizard-grid { display: flex !important; flex-direction: column !important; }
}
@media (min-width: 768px) {
  .wizard-grid { display: grid !important; }
}
</style>
