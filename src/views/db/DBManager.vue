<template>
  <div class="flex flex-col h-full min-h-0 max-w-full overflow-hidden bg-base-200">
    <!-- ===== Navicat 风格图标工具条（图标在上、文字在下，选中态高亮） ===== -->
    <div class="ng-toolbar shrink-0">
      <div class="flex items-stretch gap-0.5 px-2 py-1.5 pr-3 overflow-x-auto">
        <!-- 返回连接列表（移动端） -->
        <button
          v-if="db.activeConnection.value"
          class="ng-tool ng-tool-mobile"
          title="返回连接列表"
          @click="db.activeConnectionId.value = null">
          <SvgIcon name="chevronLeft" size="18" />
          <span>返回</span>
        </button>

        <!-- Redis -->
        <template v-if="db.activeConnection.value?.type === 'redis'">
          <button class="ng-tool ng-tool-on" title="Redis 管理器" @click="openRedisManager">
            <SvgIcon name="key" size="18" />
            <span>管理器</span>
          </button>
          <button class="ng-tool" title="Redis 控制台" @click="db.openRedisConsoleTab(db.activeConnection.value!.id, db.activeConnection.value!.name)">
            <SvgIcon name="terminal" size="18" />
            <span>控制台</span>
          </button>
          <button class="ng-tool" title="消息队列" @click="db.openRedisQueueTab(db.activeConnection.value!.id, db.activeConnection.value!.name)">
            <SvgIcon name="inbox" size="18" />
            <span>消息队列</span>
          </button>
        </template>

        <!-- Elasticsearch -->
        <template v-else-if="db.activeConnection.value?.type === 'elasticsearch'">
          <button class="ng-tool ng-tool-on" title="Elasticsearch 管理器" @click="openEsManager">
            <SvgIcon name="search" size="18" />
            <span>ES 管理器</span>
          </button>
        </template>

        <!-- 关系型数据库：与 Navicat 工具条对齐 -->
        <template v-else-if="db.activeConnection.value">
          <button class="ng-tool" title="新建查询 (Ctrl+Q)" @click="db.openSqlTab(db.activeConnection.value.id, db.activeConnection.value.name)">
            <SvgIcon name="pencil" size="18" />
            <span>查询</span>
          </button>
          <span class="ng-tool-sep"></span>
          <button class="ng-tool" title="结构同步" @click="db.openStructureSyncTab()">
            <SvgIcon name="tool" size="18" />
            <span>结构同步</span>
          </button>
          <button class="ng-tool" title="数据同步" @click="db.openDataSyncTab()">
            <SvgIcon name="package" size="18" />
            <span>数据同步</span>
          </button>
          <span class="ng-tool-sep"></span>
          <button class="ng-tool" title="数据库备份" @click="openBackupTab">
            <SvgIcon name="archive" size="18" />
            <span>备份</span>
          </button>
        </template>

        <!-- 未选连接时的提示 -->
        <span v-else class="flex items-center px-2 text-[11px] text-base-content/40">
          从左侧选择一个连接以启用工具栏
        </span>

        <div class="flex-1 min-w-2"></div>

        <!-- 右侧：当前连接状态 -->
        <span v-if="db.activeConnection.value" class="flex items-center gap-1.5 px-2.5 text-[11px] font-medium" :class="connectionTextClass">
          <span class="w-1.5 h-1.5 rounded-full animate-pulse" :class="connectionDotClass"></span>
          <span class="truncate max-w-[220px]" :title="db.activeConnection.value.name">{{ db.activeConnection.value.name }}</span>
          <span class="opacity-50 uppercase text-[9px]">{{ db.activeConnection.value.type }}</span>
        </span>
      </div>
    </div>

    <div class="flex flex-1 overflow-hidden min-w-0 max-md:flex-col">
      <!-- Left sidebar: Connection tree（移动端选中连接后隐藏，让工作区占满） -->
      <aside
        class="w-72 min-w-[260px] max-w-[500px] border-r border-base-content/10 bg-base-100 flex flex-col overflow-hidden max-md:w-full max-md:min-w-0 max-md:max-w-none max-md:border-r-0"
        :class="db.activeConnection.value ? 'max-md:hidden' : ''"
      >
        <div class="flex items-center justify-between px-3 py-2.5 border-b border-base-content/10">
          <div class="flex items-center gap-2 text-xs font-semibold text-base-content/70">
            <SvgIcon name="server" size="14" class="text-base-content/40" />
            <span>连接</span>
            <span class="text-[10px] font-normal text-base-content/30 bg-base-200 px-1.5 py-0.5 rounded-full">{{ db.sortedConnections.value.length }}</span>
          </div>
          <button @click="db.openAddForm()" class="w-6 h-6 flex items-center justify-center rounded-md bg-primary/10 text-primary hover:bg-primary/20 transition-colors cursor-pointer border-0" title="添加连接">
            <SvgIcon name="plus" size="12" />
          </button>
        </div>
        <div v-if="treeLoading && db.connections.value.length === 0" class="flex flex-col gap-2.5 p-3">
          <div v-for="i in 5" :key="i" class="flex items-center gap-2">
            <span class="w-3 h-3 shrink-0 rounded-sm bg-base-content/10 animate-pulse" :style="{ animationDelay: `${i * 70}ms` }"></span>
            <span class="h-3 flex-1 rounded bg-base-content/10 animate-pulse" :style="{ maxWidth: `${45 + ((i * 17) % 40)}%`, animationDelay: `${i * 70}ms` }"></span>
          </div>
        </div>
        <ConnectionTree
          v-else
          ref="treeRef"
          :sorted-connections="db.sortedConnections.value"
          :active-connection-id="db.activeConnectionId.value"
          :selected-table="db.selectedTable.value"
          :is-connection-expanded="db.isConnectionExpanded"
          :are-tables-expanded="db.areTablesExpanded"
          :is-database-expanded="db.isDatabaseExpanded"
          :is-schema-expanded="db.isSchemaExpanded"
          :are-db-tables-expanded="db.areDbTablesExpanded"
          :are-db-views-expanded="db.areDbViewsExpanded"
          :is-redis-database-expanded="db.isRedisDatabaseExpanded"
          :is-redis-folder-expanded="db.isRedisFolderExpanded"
          :expanded-sets="expandedSetsForTree"
          @select="db.setActiveConnection"
          @select-table="handleSelectTable"
          @open-table-data="handleOpenTableData"
          @open-table-structure="handleOpenTableStructure"
          @open-sql="handleOpenSql"
          @refresh-tables="handleRefreshTables"
          @delete-table="handleDeleteTable"
          @toggle="db.toggleConnection"
          @edit="db.openEditForm"
          @toggle-tables="db.toggleTables"
          @toggle-database="db.toggleDatabase"
          @toggle-schema="db.toggleSchema"
          @toggle-db-tables="db.toggleDbTables"
          @toggle-db-views="db.toggleDbViews"
          @toggle-redis-database="db.toggleRedisDatabase"
          @toggle-redis-folder="db.toggleRedisFolder"
          @open-redis-key="handleOpenRedisKey"
          @open-redis-queue="handleOpenRedisQueue"
          @open-es-index="handleOpenEsIndex"
          @delete-es-index="handleDeleteEsIndex"
          @add-connection="db.openAddForm"
          @delete="handleDeleteConnection"
        />
      </aside>

      <!-- Main area（移动端未选连接时隐藏，避免与列表空状态重复） -->
      <main class="flex-1 flex flex-col overflow-hidden min-w-0" :class="db.activeConnection.value ? '' : 'max-md:hidden'">
        <!-- No connection selected -->
        <div v-if="!db.activeConnection.value" class="flex-1 flex items-center justify-center p-8 bg-gradient-to-b from-base-100 to-base-200">
          <div class="flex flex-col items-center gap-5 max-w-[320px] text-center">
            <div class="w-20 h-20 rounded-2xl bg-primary/10 border border-primary/20 flex items-center justify-center shadow-sm">
              <SvgIcon name="database" size="40" stroke-width="1.5" class="text-primary/60" />
            </div>
            <div>
              <p class="text-base font-semibold text-base-content m-0 mb-1.5">选择或添加数据库连接</p>
              <p class="text-xs text-base-content/50 m-0 leading-relaxed">从左侧选择一个已保存的连接，或添加一个新的数据库连接开始工作</p>
            </div>
            <button @click="db.openAddForm()" class="btn btn-primary btn-sm gap-1.5">
              <SvgIcon name="plus" size="14" /> 添加连接
            </button>
          </div>
        </div>

        <!-- No tabs open -->
        <div v-else-if="db.tabs.value.length === 0" class="flex-1 flex items-center justify-center p-8 bg-gradient-to-b from-base-100 to-base-200">
          <template v-if="db.activeConnection.value?.type === 'redis'">
            <div class="db-empty flex max-w-[320px] flex-col items-center gap-5 text-center">
              <div class="w-20 h-20 rounded-2xl bg-red-500/10 border border-red-500/20 flex items-center justify-center shadow-sm">
                <SvgIcon name="key" size="40" stroke-width="1.5" class="text-red-500/60" />
              </div>
              <div>
                <p class="text-base font-semibold text-base-content m-0 mb-1.5">Redis 连接已就绪</p>
                <p class="text-xs text-base-content/50 m-0 leading-relaxed">浏览和管理 Redis 键值数据</p>
              </div>
              <button @click="openRedisManager" class="btn btn-primary btn-sm gap-1.5">
                <SvgIcon name="key" size="14" /> 打开 Redis 管理器
              </button>
            </div>
          </template>
          <template v-else-if="db.activeConnection.value?.type === 'elasticsearch'">
            <div class="flex flex-col items-center gap-5 max-w-[340px] text-center">
              <div class="w-20 h-20 rounded-2xl bg-indigo-500/10 border border-indigo-500/20 flex items-center justify-center shadow-sm">
                <SvgIcon name="search" size="40" stroke-width="1.5" class="text-indigo-500/60" />
              </div>
              <div>
                <p class="text-base font-semibold text-base-content m-0 mb-1.5">Elasticsearch 连接已就绪</p>
                <p class="text-xs text-base-content/50 m-0 leading-relaxed">管理索引、浏览文档、执行搜索</p>
              </div>
              <button @click="openEsManager" class="btn btn-primary btn-sm gap-1.5">
                <SvgIcon name="search" size="14" /> 打开 ES 管理器
              </button>
            </div>
          </template>
          <template v-else>
            <div class="flex flex-col items-center gap-5 max-w-[320px] text-center">
              <div class="w-20 h-20 rounded-2xl bg-primary/10 border border-primary/20 flex items-center justify-center shadow-sm">
                <SvgIcon name="file" size="40" stroke-width="1.5" class="text-primary/60" />
              </div>
              <div>
                <p class="text-base font-semibold text-base-content m-0 mb-1.5">打开一个工作区</p>
                <p class="text-xs text-base-content/50 m-0 leading-relaxed">从左侧树中选择一个表，或点击"新建查询"开始</p>
              </div>
              <button
                @click="db.openSqlTab(db.activeConnection.value.id, db.activeConnection.value.name)"
                class="btn btn-primary btn-sm gap-1.5"
              >
                <SvgIcon name="pencil" size="14" /> 新建查询
              </button>
            </div>
          </template>
        </div>

        <!-- Tabbed workspace -->
        <template v-else>
          <!-- Navicat 风格页签：激活页白底 + 顶部高亮线，未激活灰底 -->
          <div class="ng-tabbar shrink-0">
            <div
              v-for="(tab, idx) in db.tabs.value"
              :key="tab.id"
              class="ng-tabitem group"
              :class="{ 'ng-tabitem-on': db.activeTabIndex.value === idx }"
              @click="db.setActiveTab(idx)"
              :title="tab.title">
              <SvgIcon :name="getTabIcon(tab)" size="13" class="shrink-0" :class="getTabIconClass(tab)" />
              <span class="flex-1 overflow-hidden text-ellipsis whitespace-nowrap">{{ tab.title }}</span>
              <button
                class="ng-tabclose"
                :class="{ 'opacity-100': db.activeTabIndex.value === idx }"
                @click.stop="db.closeTab(tab.id)"
                title="关闭">
                <SvgIcon name="x" size="11" stroke-width="2" />
              </button>
            </div>
            <div class="flex-1 min-w-2"></div>
          </div>

          <!-- Active tab content -->
          <div class="flex-1 overflow-hidden flex flex-col min-w-0 bg-base-200">
            <!-- SQL Query tab -->
            <template v-if="activeTab?.type === 'sql'">
              <div class="flex flex-col h-full gap-0 overflow-hidden">
                <SqlEditor
                  ref="sqlEditorRef"
                  :connection="getTabConnection(activeTab)"
                  :executing="executing"
                  :error="error"
                  :history="db.queryHistory.value"
                  :initialSql="activeTab.sql"
                  @execute="handleExecute"
                  @clear="clearError"
                  @rerun="handleRerun"
                  @input="(v) => { if (activeTab?.type === 'sql') activeTab.sql = v }"
                  @clear-history="db.queryHistory.value = []"
                />
                <DataGrid
                  v-if="resultRows.length > 0 || executing"
                  ref="sqlGridRef"
                  :rows="resultRows"
                  :total="resultTotal"
                  :page="currentPage"
                  :page-size="pageSize"
                  :loading="executing"
                  :paginated="false"
                  readonly
                  :column-comments="columnComments"
                  :column-types="columnTypes"
                  :sort-column="activeSort?.column || null"
                  :sort-direction="activeSort?.direction || 'asc'"
                  title="query-result"
                      :storage-key="`sql-${activeTab.connectionId}`"
                  @filter="handleFilterApply"
                  @filter-clear="handleFilterClear"
                  @refresh="() => doExecute(activeTab?.type === 'sql' ? (activeTab.sql || '') : '')"
                  @sort="handleSort"
                />
              </div>
            </template>

            <!-- Table Data tab（Navicat 风格：工具栏 + 网格 + SQL 预览栏，右侧信息面板） -->
            <template v-else-if="activeTab?.type === 'tableData'">
              <div class="flex flex-col h-full overflow-hidden">
                <!-- Navicat 风格二级工具栏 -->
                <div class="flex items-center gap-0.5 px-2 h-9 border-b border-base-content/10 bg-base-200/60 shrink-0 overflow-x-auto">
                  <span class="flex items-center gap-1.5 px-1.5 text-xs font-semibold text-base-content min-w-0">
                    <SvgIcon name="barChart" size="13" class="text-primary shrink-0" />
                    <span class="truncate max-w-[220px]" :title="`${activeTab.tableName}${activeTab.dbName ? ' @ ' + activeTab.dbName : ''}`">{{ activeTab.tableName }}</span>
                    <span v-if="activeTab.dbName" class="text-[10px] font-normal text-base-content/40 truncate max-w-[140px]">@ {{ activeTab.dbName }}</span>
                  </span>
                  <span class="ng-tb-sep"></span>
                  <button class="ng-tb-btn ng-tb-btn-text" title="查看表结构" @click="openStructureFromData">
                    <SvgIcon name="grid" size="13" class="ng-tbi ng-tbi-grid" /> 结构
                  </button>
                  <span class="ng-tb-sep"></span>
                  <button class="ng-tb-btn ng-tb-btn-text" title="在此表上新建查询" @click="openQueryFromData">
                    <SvgIcon name="pencil" size="13" class="ng-tbi ng-tbi-query" /> 查询
                  </button>
                  <span class="ng-tb-sep"></span>
                  <button class="ng-tb-btn ng-tb-btn-text" title="复制 SELECT 语句" @click="copySelectSql">
                    <SvgIcon name="copy" size="13" class="ng-tbi ng-tbi-copy" /> 复制 SQL
                  </button>
                  <div class="flex-1"></div>
                  <button
                    class="ng-tb-btn"
                    :class="{ 'ng-tb-btn-on': infoPanelVisible }"
                    title="对象信息面板"
                    @click="infoPanelVisible = !infoPanelVisible">
                    <SvgIcon name="info" size="13" />
                  </button>
                </div>

                <!-- 主区 + 右侧信息面板 -->
                <div class="flex flex-1 overflow-hidden min-w-0">
                  <div class="flex flex-col flex-1 overflow-hidden min-w-0">
                    <DataGrid
                      ref="tableDataGridRef"
                      :rows="resultRows"
                      :total="resultTotal"
                      :page="currentPage"
                      :page-size="pageSize"
                      :loading="tableLoading"
                      :primary-key-columns="tablePrimaryKeyColumns"
                      :column-comments="columnComments"
                      :column-types="columnTypes"
                      :sort-column="activeSort?.column || null"
                      :sort-direction="activeSort?.direction || 'asc'"
                      :title="activeTab.tableName"
                      :storage-key="`${activeTab.connectionId}|${activeTab.dbName || ''}|${activeTab.tableName}`"
                      @prev-page="handlePrevPage"
                      @next-page="handleNextPage"
                      @page-size-change="handlePageSizeChange"
                      @jump-page="handleJumpPage"
                      @filter="handleFilterApply"
                      @filter-clear="handleFilterClear"
                      @batch-update="handleBatchUpdate"
                      @insert-row="handleInsertRow"
                      @delete-row="handleDeleteRow"
                      @delete-rows="handleDeleteRows"
                      @refresh="loadTableData"
                      @sort="handleSort"
                    />
                    <!-- 底部 SQL 预览栏（Navicat 底部「正在执行的语句」）：
                         多行可换行 + 最高 3 行，避免长 SQL 被单行截断看不到 WHERE 条件 -->
                    <div class="ng-sqlbar shrink-0">
                      <SvgIcon name="terminal" size="11" class="ng-sqlbar-icon" />
                      <code class="ng-sqlbar-code" :title="builtTableSql">{{ builtTableSql }}</code>
                      <button class="ng-sqlbar-copy" title="复制 SQL" @click="copySelectSql">
                        <SvgIcon name="copy" size="11" />
                      </button>
                    </div>
                  </div>
                  <aside v-if="infoPanelVisible" class="w-64 min-w-[200px] max-w-[320px] border-l border-base-content/10 overflow-hidden max-lg:hidden">
                    <TableInfoPanel
                      :key="`${activeTab.connectionId}|${activeTab.dbName || ''}|${activeTab.tableName}`"
                      :connection-id="activeTab.connectionId"
                      :db-name="activeTab.dbName"
                      :table-name="activeTab.tableName || ''"
                      :db-type="getTabDbType(activeTab) || 'mysql'"
                    />
                  </aside>
                </div>
              </div>
            </template>

            <!-- Table Structure tab -->
            <template v-else-if="activeTab?.type === 'tableStructure'">
              <TableStructure
                :connection-id="activeTab.connectionId"
                :table-name="activeTab.tableName || ''"
                :db-name="activeTab.dbName"
                :db-type="getTabDbType(activeTab)"
              />
            </template>

            <!-- Redis Console tab -->
            <template v-else-if="activeTab?.type === 'redisConsole'">
              <div class="flex flex-col h-full overflow-hidden">
                <div class="flex items-center gap-2 px-3 py-2 border-b border-base-content/10 bg-base-100 shrink-0">
                  <span class="w-6 h-6 rounded-md bg-red-500/10 text-red-500 flex items-center justify-center shrink-0">
                    <SvgIcon name="terminal" size="12" />
                  </span>
                  <span class="text-sm font-semibold text-base-content">Redis 控制台</span>
                  <span class="text-xs text-base-content/30">·</span>
                  <span class="text-xs text-base-content/50 truncate">{{ activeTab.connectionName }}</span>
                  <span v-if="redisExecuting" class="ml-auto text-[10px] text-base-content/40 flex items-center gap-1">
                    <span class="loading loading-spinner loading-xs"></span> 执行中
                  </span>
                </div>
                <div class="flex-1 flex flex-col p-3 gap-2 overflow-hidden bg-base-200">
                  <div class="flex-1 overflow-y-auto p-3 bg-[#1e1e2e] border border-base-content/10 rounded-lg font-mono text-xs leading-relaxed text-base-content/90 shadow-inner" ref="redisOutputRef">
                    <div v-for="(msg, idx) in redisMessages" :key="idx" class="py-0.5" :class="{'text-emerald-400': msg.type === 'input', 'text-base-content/90': msg.type === 'output', 'text-red-400': msg.type === 'error'}">
                      <span class="font-semibold opacity-70">{{ msg.prefix }}</span>
                      <span class="break-all">{{ msg.content }}</span>
                    </div>
                    <div v-if="redisMessages.length === 0" class="text-base-content/30 text-center p-8 italic">
                      输入 Redis 命令，例如: GET key, KEYS *, INFO
                    </div>
                  </div>
                  <div class="flex items-center gap-2 bg-[#1e1e2e] border border-base-content/10 rounded-lg px-3 py-2">
                    <span class="font-mono text-sm font-bold text-emerald-400">&gt;</span>
                    <input
                      v-model="redisCommand"
                      @keydown.enter="executeRedis"
                      @keydown.arrow-up.prevent="redisHistoryUp"
                      @keydown.arrow-down.prevent="redisHistoryDown"
                      class="flex-1 bg-transparent border-0 outline-none font-mono text-xs text-base-content placeholder:text-base-content/30"
                      placeholder="输入 Redis 命令... (↑/↓ 切换历史)"
                      spellcheck="false"
                    />
                    <button @click="executeRedis" class="btn btn-primary btn-xs gap-1" :disabled="redisExecuting">
                      <SvgIcon name="play" size="10" /> 执行
                    </button>
                  </div>
                </div>
              </div>
            </template>

            <!-- Redis Manager tab (Navicat-like) -->
            <template v-else-if="activeTab?.type === 'redisManager'">
              <RedisManager
                :connection-id="activeTab.connectionId"
                :connection-name="activeTab.connectionName"
                :connection="db.connections.value.find(c => c.id === activeTab!.connectionId)"
                :initial-key="activeTab.initialKey"
                :initial-key-b64="activeTab.initialKeyB64"
                :redis-db-index="activeTab.redisDbIndex"
              />
            </template>

            <!-- Elasticsearch Manager tab -->
            <template v-else-if="activeTab?.type === 'esManager'">
              <EsManager
                :connection-id="activeTab.connectionId"
                :connection-name="activeTab.connectionName"
                :connection="db.connections.value.find(c => c.id === activeTab!.connectionId)"
                :initial-index="esInitialIndex"
                :delete-request="esDeleteRequest"
                @index-refreshed="() => treeRef?.refreshEsIndices(activeTab!.connectionId)"
              />
            </template>

            <!-- Redis Queue tab -->
            <template v-else-if="activeTab?.type === 'redisQueue'">
              <RedisQueueManager
                :connection-id="activeTab.connectionId"
                :connection-name="activeTab.connectionName"
                :connection="db.connections.value.find(c => c.id === activeTab!.connectionId)"
                :redis-db-index="activeTab.redisDbIndex"
              />
            </template>

            <!-- Structure Sync tab -->
            <template v-else-if="activeTab?.type === 'structureSync'">
              <StructureSync />
            </template>

            <!-- Data Sync tab -->
            <template v-else-if="activeTab?.type === 'dataSync'">
              <DataSync />
            </template>

            <!-- Database Backup tab -->
            <template v-else-if="activeTab?.type === 'backup'">
              <DBBackup :connection-id="activeTab.connectionId" :connection-name="activeTab.connectionName" />
            </template>
          </div>
        </template>
      </main>
    </div>

    <!-- Connection form modal -->
    <ConnectionForm
      v-if="db.showConnectionForm.value"
      :form="connectionForm"
      :is-editing="!!db.editingConnection.value"
      :test-result="testResult"
      :testing="testing"
      @close="db.closeForm"
      @save="handleSaveConnection"
      @test="handleTestConnection"
    />

    <!-- Confirm dialog (replaces native confirm) -->
    <Modal :model-value="confirmDialog.show" @update:model-value="(v: boolean) => confirmDialog.show = v" :title="confirmDialog.title" width="440px">
      <div class="flex gap-3 items-start">
        <div class="w-9 h-9 rounded-full flex items-center justify-center shrink-0"
          :class="confirmDialog.danger ? 'bg-error/10 text-error' : 'bg-warning/10 text-warning'">
          <SvgIcon :name="confirmDialog.danger ? 'alertTriangle' : 'alertCircle'" size="18" />
        </div>
        <p class="text-sm text-base-content/80 m-0 whitespace-pre-wrap leading-relaxed">{{ confirmDialog.message }}</p>
      </div>
      <template #footer>
        <button class="btn btn-ghost btn-sm" @click="confirmDialog.show = false">取消</button>
        <button class="btn btn-sm gap-1.5" :class="confirmDialog.danger ? 'btn-error' : 'btn-primary'" @click="handleConfirm">
          <SvgIcon name="check" size="14" /> 确认
        </button>
      </template>
    </Modal>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'DBManager' })
import SvgIcon from '@/components/ui/SvgIcon.vue'
import Modal from '@/components/ui/Modal.vue'
import * as logger from '../../services/logger'
import { ref, computed, watch, nextTick, onMounted } from 'vue'
import { useDBManager, type DBConnection, type WorkspaceTab } from '../../composables/useDBManager'
import ConnectionTree from './ConnectionTree.vue'
import ConnectionForm from './ConnectionForm.vue'
import SqlEditor from './SqlEditor.vue'
import DataGrid from './DataGrid.vue'
import TableInfoPanel from './TableInfoPanel.vue'
import { useTableMeta } from './composables/useTableMeta'
import TableStructure from './TableStructure.vue'
import RedisManager from './RedisManager.vue'
import RedisQueueManager from './RedisQueueManager.vue'
import EsManager from './EsManager.vue'
import StructureSync from './StructureSync.vue'
import DataSync from './DataSync.vue'
import DBBackup from './DBBackup.vue'
import type { FilterCondition } from './FilterBar.vue'
import { useToast } from '../../composables/useToast'
import { getTauriAPI } from '../../utils/tauri-api'
import { isAdminUser, ADMIN_ONLY_HINT } from '../../utils/userRole'

const db = useDBManager()
const toast = useToast()
const treeRef = ref<InstanceType<typeof ConnectionTree> | null>(null)
// 首屏连接列表加载中：左树显示骨架行，避免闪空白
const treeLoading = ref(true)

// Convert Date objects and ISO strings to MySQL-compatible format before IPC
// JSON.stringify turns Date into ISO string ('2026-04-21T16:00:00.000Z') which MySQL DATE columns reject
function sanitizeForDB(obj: Record<string, unknown> | null): Record<string, unknown> | null {
  if (!obj) {return obj}
  // 深度克隆剥离 Vue Proxy，避免嵌套对象/数组触发 IPC 克隆错误
  const cloned = JSON.parse(JSON.stringify(obj))
  const result: Record<string, unknown> = {}
  for (const [key, val] of Object.entries(cloned)) {
    if (val instanceof Date && !isNaN(val.getTime())) {
      const pad = (n: number) => String(n).padStart(2, '0')
      result[key] = `${val.getFullYear()}-${pad(val.getMonth() + 1)}-${pad(val.getDate())} ${pad(val.getHours())}:${pad(val.getMinutes())}:${pad(val.getSeconds())}`
    } else if (typeof val === 'string' && /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}/.test(val)) {
      const d = new Date(val)
      if (!isNaN(d.getTime())) {
        const pad = (n: number) => String(n).padStart(2, '0')
        result[key] = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`
      } else {
        result[key] = val
      }
    } else {
      result[key] = val
    }
  }
  return result
}
const sqlEditorRef = ref<InstanceType<typeof SqlEditor> | null>(null)
const tableDataGridRef = ref<InstanceType<typeof DataGrid> | null>(null)
const sqlGridRef = ref<InstanceType<typeof DataGrid> | null>(null)
const redisOutputRef = ref<HTMLDivElement | null>(null)
// Navicat 风格右侧对象信息面板（表数据 tab）
const infoPanelVisible = ref(true)
// 列名 -> 列类型（列头第二行）
const columnTypes = ref<Record<string, string>>({})

// UI state
const executing = ref(false)
const testing = ref(false)
const error = ref<string | null>(null)
const testResult = ref<{ success: boolean; error?: string } | null>(null)
const resultRows = ref<Record<string, unknown>[]>([])
const resultTotal = ref(0)
const currentPage = ref(1)
const pageSize = ref(100)
const tableLoading = ref(false)
const activeFilters = ref<FilterCondition[]>([])
const filterApplied = ref(false)
const columnComments = ref<Record<string, string>>({})
const activeSort = ref<{ column: string; direction: 'asc' | 'desc' } | null>(null)

// Connection form state
const connectionForm = ref<DBConfig>({
  id: '',
  name: '',
  type: 'mysql',
  host: '127.0.0.1',
  port: 3306,
  user: '',
  password: '',
  database: ''
})

// Redis console state
const redisCommand = ref('')
const redisExecuting = ref(false)
const redisMessages = ref<Array<{ type: string; prefix: string; content: string }>>([])
const redisHistory = ref<string[]>([])
const redisHistoryIndex = ref(-1)

// ES 从连接树选中索引 -> 传递给 EsManager 选中
const esInitialIndex = ref<string | null>(null)
// ES 从连接树右键删除 -> 触发 EsManager 的删除确认（用 self-incrementing 时间戳驱动 watch）
const esDeleteRequest = ref<{ index: string; ts: number } | null>(null)

// Confirm dialog state (replaces native confirm())
const confirmDialog = ref<{ show: boolean; title: string; message: string; danger: boolean; onConfirm: (() => void) | null }>({
  show: false, title: '', message: '', danger: false, onConfirm: null,
})

function showConfirm(title: string, message: string, onConfirm: () => void, danger = false) {
  confirmDialog.value = { show: true, title, message, danger, onConfirm }
}

function handleConfirm() {
  confirmDialog.value.onConfirm?.()
  confirmDialog.value.show = false
  confirmDialog.value.onConfirm = null
}

const activeTab = computed(() => db.activeTab.value)

// 底部 SQL 预览栏（Navicat 底部「正在执行的语句」），跟随筛选/排序/分页实时重算
const builtTableSql = computed(() => {
  const tab = activeTab.value
  if (!tab || tab.type !== 'tableData' || !tab.tableName) {return ''}
  const conn = db.connections.value.find(c => c.id === tab.connectionId)
  const isPg = conn?.type === 'postgresql'
  const isSqlite = conn?.type === 'sqlite'
  const qi = (n: string) => isSqlite ? `"${n}"` : isPg ? `"${n}"` : `\`${n}\``
  const ref = tab.dbName ? `${qi(tab.dbName)}.${qi(tab.tableName)}` : qi(tab.tableName)
  let sql = `SELECT * FROM ${ref}`
  if (filterApplied.value && activeFilters.value.length > 0) {
    const parts = activeFilters.value
      .filter(f => f.column && f.operator)
      .map((f, i) => {
        let expr = `${qi(f.column)} ${f.operator}`
        if (['IS NULL', 'IS NOT NULL'].includes(f.operator)) {expr = `${qi(f.column)} ${f.operator}`}
        else if (f.operator === 'BETWEEN') {expr = `${qi(f.column)} BETWEEN ? AND ?`}
        else {expr = `${qi(f.column)} ${f.operator} ?`}
        return i === 0 ? expr : `${f.logic} ${expr}`
      })
    if (parts.length) {sql += ` WHERE ${parts.join(' ')}`}
  }
  if (activeSort.value?.column) {
    sql += ` ORDER BY ${qi(activeSort.value.column)} ${activeSort.value.direction === 'desc' ? 'DESC' : 'ASC'}`
  }
  sql += pageSize.value ? ` LIMIT ${pageSize.value} OFFSET ${(currentPage.value - 1) * pageSize.value}` : ''
  return sql
})

// 表数据工具栏动作：跳结构 / 新建查询 / 复制 SELECT
function openStructureFromData() {
  const tab = activeTab.value
  if (!tab || tab.type !== 'tableData') {return}
  const conn = db.connections.value.find(c => c.id === tab.connectionId)
  if (conn) {db.openTableStructureTab(conn.id, conn.name, tab.tableName || '', tab.dbName)}
}
function openQueryFromData() {
  const tab = activeTab.value
  if (!tab || tab.type !== 'tableData' || !tab.connectionId) {return}
  const conn = db.connections.value.find(c => c.id === tab.connectionId)
  if (conn) {handleOpenSql(conn.id, tab.tableName, tab.dbName)}
}
async function copySelectSql() {
  if (!builtTableSql.value) {return}
  try {
    await navigator.clipboard.writeText(builtTableSql.value)
    toast.success('SQL 已复制')
  } catch {
    toast.error('复制失败')
  }
}

// Database type → text/dot color classes (工具条右侧连接状态)
const expandedSetsForTree = computed(() => db.expandedState.value)
const connectionTextClass = computed(() => {
  const t = db.activeConnection.value?.type
  switch (t) {
    case 'redis': return 'text-red-500'
    case 'sqlite': return 'text-emerald-500'
    case 'postgresql': return 'text-blue-500'
    default: return 'text-base-content/70'
  }
})
const connectionDotClass = computed(() => {
  const t = db.activeConnection.value?.type
  switch (t) {
    case 'redis': return 'bg-red-500'
    case 'sqlite': return 'bg-emerald-500'
    case 'postgresql': return 'bg-blue-500'
    default: return 'bg-primary'
  }
})

function getTabIcon(tab: WorkspaceTab | null): string {
  if (!tab) {return 'file'}
  switch (tab.type) {
    case 'sql': return 'pencil'
    case 'tableData': return 'barChart'
    case 'tableStructure': return 'grid'
    case 'redisConsole': return 'terminal'
    case 'redisManager': return 'key'
    case 'esManager': return 'search'
    case 'structureSync': return 'tool'
    case 'dataSync': return 'package'
    case 'backup': return 'archive'
    default: return 'file'
  }
}

function getTabIconClass(tab: WorkspaceTab | null): string {
  if (!tab) {return ''}
  switch (tab.type) {
    case 'redisConsole': return 'text-red-500'
    case 'redisManager': return 'text-red-500'
    case 'esManager': return 'text-indigo-500'
    case 'backup': return 'text-orange-500'
    case 'tableStructure': return 'text-primary'
    default: return ''
  }
}

function getTabConnection(tab: WorkspaceTab | null): DBConnection | null {
  if (!tab) {return null}
  return db.connections.value.find(c => c.id === tab.connectionId) || null
}

function getTabDbType(tab: WorkspaceTab | null): 'mysql' | 'postgresql' | 'sqlite' | undefined {
  if (!tab) {return undefined}
  const conn = db.connections.value.find(c => c.id === tab.connectionId)
  return conn?.type as 'mysql' | 'postgresql' | 'sqlite' | undefined
}

function resetForm() {
  connectionForm.value = {
    id: '',
    name: '',
    type: 'mysql',
    host: '127.0.0.1',
    port: 3306,
    user: '',
    password: '',
    database: ''
  }
}

// Watch editing connection changes
watch(() => db.editingConnection.value, (conn) => {
  if (conn) {
    connectionForm.value = { ...conn, user: conn.user || '' }
  } else {
    resetForm()
  }
})

async function handleSaveConnection(form: DBConfig) {
  if (!form.name.trim()) {
    toast.warning('请输入连接名称')
    return
  }

  if (db.editingConnection.value) {
    db.updateConnection(db.editingConnection.value.id, form)
    toast.success('连接已更新')
  } else {
    const conn = db.addConnection(form)
    db.setActiveConnection(conn.id)
    toast.success('连接已添加')
  }
  db.closeForm()
  resetForm()
  testResult.value = null
}

async function handleTestConnection(form: DBConfig) {
  testing.value = true
  testResult.value = null
  try {
    // ⚠️ 剥离 Vue Proxy，否则 Tauri IPC 的 structuredClone 会失败
    const plainForm = JSON.parse(JSON.stringify(form))
    const result = await getTauriAPI().dbTest(plainForm)
    testResult.value = result || { success: false, error: '无法调用测试接口' }
  } catch (e: any) {
    testResult.value = { success: false, error: e?.message || '测试失败' }
  } finally {
    testing.value = false
  }
}

async function handleDeleteConnection(id: string) {
  showConfirm(
    '删除连接',
    '确定要删除此连接吗？此操作不可撤销。',
    () => {
      db.deleteConnection(id)
      toast.success('连接已删除')
    },
    true,
  )
}

function openRedisManager() {
  if (!db.activeConnection.value) {return}
  db.openRedisManagerTab(db.activeConnection.value.id, db.activeConnection.value.name)
}

function openEsManager() {
  if (!db.activeConnection.value) {return}
  db.openEsManagerTab(db.activeConnection.value.id, db.activeConnection.value.name)
}

function openBackupTab() {
  if (!db.activeConnection.value) {return}
  db.openBackupTab(db.activeConnection.value.id, db.activeConnection.value.name)
}

function handleOpenRedisQueue(connId: string, dbIndex: number) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (conn) {
    db.openRedisQueueTab(connId, conn.name, dbIndex)
  }
}

async function handleExecute(sqlText: string) {
  if (!db.activeConnection.value) {return}

  // Check if connection requires approval
  if ((db.activeConnection.value as any).requiresApproval) {
    const preview = sqlText.length > 300 ? sqlText.substring(0, 300) + '...' : sqlText
    showConfirm(
      '安全审核',
      `数据库「${db.activeConnection.value.name}」已开启安全审核，请确认执行以下 SQL：\n\n${preview}`,
      () => doExecute(sqlText),
      false,
    )
    return
  }

  doExecute(sqlText)
}

/**
 * 是否为**破坏性** SQL（决定是否二次确认）。
 *
 * 不做成"所有写语句都确认"的理由：带 WHERE 的 INSERT/UPDATE 是日常操作，
 * 每次都弹窗会把功能变烦，用户最终无脑点确认 —— 那样反而更危险。
 */
function isDestructiveSql(sql: string): boolean {
  // ★ 必须先剥掉注释，否则 `-- x\nDROP TABLE users` 会因为"不以 DROP 开头"
  //   而绕过判定（我第一版就是按 `^DROP` 判的，靠测试抓出来）。
  const stripped = sql
    .replace(/\/\*[\s\S]*?\*\//g, ' ')   /* 块注释 */
    .replace(/--[^\n]*/g, ' ')             /* 行注释 */
  const s = stripped.trim().toUpperCase().replace(/\s+/g, ' ')
  if (/^(DROP|TRUNCATE)\b/.test(s)) {return true}
  // 无 WHERE 的 DELETE = 清空整表；无 WHERE 的 UPDATE = 整表覆写
  if (/^DELETE\b/.test(s) && !/\bWHERE\b/.test(s)) {return true}
  if (/^UPDATE\b/.test(s) && !/\bWHERE\b/.test(s)) {return true}
  // 改结构 / 改权限
  if (/^(ALTER|GRANT|REVOKE)\b/.test(s)) {return true}
  return false
}

async function doExecute(sqlText: string, confirmed = false) {
  if (!db.activeConnection.value) {return}
  executing.value = true
  error.value = null
  currentPage.value = 1

  const startTime = performance.now()
  try {
    // ⚠️ 剥离 Vue Proxy，否则 Tauri IPC 的 structuredClone 会失败
    const plainSql = sqlText
    // 只读语句走 dbQuery（白名单），写语句走 dbExecuteWrite（GUI 写通道）
    const upper = plainSql.trim().toUpperCase()
    const isReadOnly = ['SELECT', 'SHOW', 'EXPLAIN', 'DESC', 'DESCRIBE', 'PRAGMA'].some(p => {
      return upper === p || (upper.startsWith(p) && (upper.length === p.length || /\s/.test(upper.slice(p.length, p.length + 1))))
    })
    // 非管理员执行写语句会被后端 requires_admin 拦下。这里提前给出**明确原因**，
    // 避免用户看到一条像是 bug 的报错（后端错误信息仍会原样透传，安全判定不依赖此处）。
    if (!isReadOnly && !isAdminUser()) {
      error.value = `当前账号不是管理员，无法执行写语句（${ADMIN_ONLY_HINT}）。只读语句（SELECT/SHOW/EXPLAIN 等）不受影响。`
      resultRows.value = []
      resultTotal.value = 0
      return
    }
    // ★ 破坏性写语句必须二次确认。
    //
    // 2026-10-15 浏览器实测：在「查询」编辑器里输入 `DROP TABLE users` 点「执行」，
    // **表被真的删掉了**（随后查询报 `no such table: users`）。
    // 链路本身"是对的"：前端按前缀分流 → 非只读走 `dbExecuteWrite` 写通道
    // → 该命令后端 admin-only，而我是 admin 所以放行。
    // 问题在**界面没有任何"这是写操作"的提示** —— 用户以为在"查询"里试 SQL，
    // 结果不可逆地改了库。只读通道的白名单拦不住它，因为根本没走那条路。
    //
    // 只对**破坏性**动词拦截（DROP/TRUNCATE/无 WHERE 的 DELETE·UPDATE/ALTER…），
    // 带 WHERE 的普通 INSERT/UPDATE 不打扰 —— 否则用户会无脑点确认，反而更危险。
    if (!confirmed && !isReadOnly && isDestructiveSql(plainSql)) {
      // ★ 必须带 `confirmed` 凭证：确认后回调会**重新进入本函数**，
      //   若不再判断一次就会**无限弹窗**。第一版我就漏了这个参数。
      showConfirm(
        '确认执行破坏性语句',
        `${plainSql.trim().slice(0, 200)}\n\n该操作可能不可逆（删表 / 清空数据 / 改结构）。`,
        () => { void doExecute(sqlText, true) },
        true,
      )
      return
    }
    const queryResult = isReadOnly
      ? await getTauriAPI().dbQuery(db.activeConnection.value.id, plainSql)
      : await getTauriAPI().dbExecuteWrite(db.activeConnection.value.id, plainSql)
    const execTime = Math.round(performance.now() - startTime)

    // dbQuery/dbExecuteWrite 失败时返回 { success: false, error } 且不抛异常——必须显式检查，
    // 否则语法错误/权限错误会显示 0 行并记为成功（绿色）
    if (queryResult && typeof queryResult === 'object' && 'success' in queryResult && (queryResult as any).success === false) {
      const errMsg = (queryResult as any).error || '查询执行失败'
      error.value = String(errMsg)
      resultRows.value = []
      resultTotal.value = 0
      // ok=false：本次是**失败**的执行，状态栏不得显示「已执行: …」
      sqlEditorRef.value?.recordExecution(execTime, 0, false)
      db.addQueryRecord({
        sql: sqlText,
        connectionId: db.activeConnection.value.id,
        success: false,
        error: error.value,
        executionTime: execTime
      })
      return
    }

    // dbQuery 返回 { success, rows } 或 { success, error }
    let rows: Record<string, unknown>[] = []
    if (queryResult && typeof queryResult === 'object' && 'rows' in queryResult) {
      rows = (queryResult as any).success ? ((queryResult as any).rows as Record<string, unknown>[]) || [] : []
    } else if (Array.isArray(queryResult)) {
      rows = queryResult as Record<string, unknown>[]
    }

    resultRows.value = rows
    resultTotal.value = rows.length

    // Update SqlEditor status bar
    sqlEditorRef.value?.recordExecution(execTime, rows.length)
    // 结果网格状态栏也显示耗时（DataGrid 暴露 recordExecTime）
    nextTick(() => sqlGridRef.value?.recordExecTime(execTime))

    db.addQueryRecord({
      sql: sqlText,
      connectionId: db.activeConnection.value.id,
      success: true,
      rowCount: rows.length,
      executionTime: execTime
    })
  } catch (e: any) {
    const execTime = Math.round(performance.now() - startTime)
    error.value = e?.message || '查询执行失败'
    db.addQueryRecord({
      sql: sqlText,
      connectionId: db.activeConnection.value!.id,
      success: false,
      error: error.value ?? undefined,
      executionTime: execTime
    })
  } finally {
    executing.value = false
  }
}

function handleRerun(sqlText: string) {
  // Update the active tab's SQL if it's a SQL tab
  if (activeTab.value?.type === 'sql') {
    activeTab.value.sql = sqlText
  }
  // 历史记录点击应真正重新执行（SqlEditor 的 rerun 语义 = 再次运行）
  doExecute(sqlText)
}

function handleSelectTable(connId: string, table: string, dbName?: string) {
  db.selectTable(table)
  // Open table data in a new tab
  const conn = db.connections.value.find(c => c.id === connId)
  if (conn) {
    db.openTableDataTab(connId, conn.name, table, dbName)
    // Also auto-load the data
    loadTableDataForTab(connId, table)
    loadTablePrimaryKeys()
  }
}

function handleOpenSql(connId: string, table?: string, dbName?: string) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (!conn) {return}
  // 表名带库前缀，跨库连接下不会查到错误的 schema
  const ref = table ? (dbName ? `\`${dbName}\`.\`${table}\`` : `\`${table}\``) : 'table_name'
  const sql = table
    ? `-- ${conn.name}${dbName ? ' · ' + dbName : ''} - ${table}\nSELECT * FROM ${ref} LIMIT 100;`
    : `-- ${conn.name}\nSELECT * FROM ${ref} LIMIT 100;`
  db.openSqlTab(connId, conn.name, sql, { tableName: table, dbName })
}

function handleOpenTableData(connId: string, table: string, dbName?: string) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (conn) {
    db.openTableDataTab(connId, conn.name, table, dbName)
    loadTableDataForTab(connId, table)
  }
}

function handleOpenTableStructure(connId: string, table: string, dbName?: string) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (conn) {
    db.openTableStructureTab(connId, conn.name, table, dbName)
  }
}

function handleOpenRedisKey(connId: string, dbIndex: number, key: string, keyB64?: string) {
  logger.info(`[DBManager] handleOpenRedisKey called: ${JSON.stringify({ connId, dbIndex, key })}`)
  const conn = db.connections.value.find(c => c.id === connId)
  logger.info('[DBManager] connection found:', conn ? conn.name : 'NOT FOUND')
  if (conn) {
    const tab = db.openRedisManagerTab(connId, conn.name, key, dbIndex, keyB64)
    logger.info(`[DBManager] tab opened/activated: ${tab ? tab.id : 'null'}, initialKey: ${tab?.initialKey}`)
  }
}

// 从连接树点击 ES 索引 -> 打开/复用 ES 管理器并选中该索引
function handleOpenEsIndex(connId: string, index: string) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (conn) {
    db.openEsManagerTab(connId, conn.name)
    esInitialIndex.value = index
  }
}

// 右键删除 ES 索引：打开 ES 管理器并触发其删除确认
function handleDeleteEsIndex(connId: string, index: string) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (conn) {
    db.openEsManagerTab(connId, conn.name)
    esInitialIndex.value = index
    esDeleteRequest.value = { index, ts: Date.now() }
  }
}

function handleRefreshTables(connId: string) {
  treeRef.value?.refreshTables(connId)
  toast.success('表列表已刷新')
}

async function handleDeleteTable(connId: string, table: string, dbName?: string) {
  const conn = db.connections.value.find(c => c.id === connId)
  if (!conn) {return}

  // Check if connection requires approval
  if ((conn as any).requiresApproval) {
    toast.error('此连接已开启安全审核，删除表操作被禁止')
    return
  }

  showConfirm(
    '删除表',
    `确定要删除表「${table}」吗？\n\n此操作不可撤销，表中的所有数据都将被永久删除。`,
    async () => {
      try {
        // Build DROP TABLE SQL based on database type
        let sql: string
        if (conn.type === 'mysql') {
          const tableRef = dbName ? `\`${dbName}\`.\`${table}\`` : `\`${table}\``
          sql = `DROP TABLE ${tableRef}`
        } else if (conn.type === 'postgresql') {
          const tableRef = dbName ? `${dbName}.${table}` : table
          sql = `DROP TABLE ${tableRef}`
        } else if (conn.type === 'sqlite') {
          sql = `DROP TABLE "${table}"`
        } else {
          toast.error('不支持此数据库类型的删除表操作')
          return
        }

        const result = await getTauriAPI().dbExecuteWrite(connId, sql)
        if (result && typeof result === 'object' && 'success' in result && (result as any).success) {
          toast.success(`表「${table}」已删除`)
          // Refresh table list
          treeRef.value?.refreshTables(connId)
        } else {
          toast.error('删除失败: ' + ((result as any)?.error || '未知错误'))
        }
      } catch (e: any) {
        toast.error('删除失败: ' + (e?.message || '未知错误'))
      }
    },
    true,
  )
}

async function fetchColumnComments(connId: string, table: string, dbName?: string) {
  try {
    const conn = db.connections.value.find(c => c.id === connId)
    if (!conn || conn.type === 'redis') {return}

    const safeTable = table.replace(/'/g, "''")
    let sql: string
    if (conn.type === 'mysql') {
      const safeDb = dbName ? dbName.replace(/'/g, "''") : ''
      const dbCond = safeDb ? `TABLE_SCHEMA = '${safeDb}'` : 'TABLE_SCHEMA = DATABASE()'
      // 同时取注释和列类型，列头三行展示用
      sql = `SELECT COLUMN_NAME, COLUMN_TYPE, COLUMN_COMMENT FROM INFORMATION_SCHEMA.COLUMNS WHERE ${dbCond} AND TABLE_NAME = '${safeTable}'`
    } else if (conn.type === 'postgresql') {
      sql = `SELECT a.attname AS column_name, format_type(a.atttypid, a.atttypmod) AS column_type, col_description(a.attrelid, a.attnum) AS column_comment FROM pg_attribute a JOIN pg_class c ON a.attrelid = c.oid JOIN pg_namespace n ON c.relnamespace = n.oid WHERE n.nspname = 'public' AND c.relname = '${safeTable}' AND a.attnum > 0 AND NOT a.attisdropped`
    } else {
      // SQLite: 无原生列注释，只拿类型
      sql = `SELECT name AS column_name, type AS column_type, '' AS column_comment FROM pragma_table_info('${safeTable.replace(/'/g, "''")}')`
    }

    const result = await getTauriAPI().dbQuery(connId, sql)
    let rows: any[] = []
    if (result && typeof result === 'object' && 'rows' in result) {
      rows = (result as any).success ? ((result as any).rows || []) : []
    } else if (Array.isArray(result)) {
      rows = result
    }

    const comments: Record<string, string> = {}
    const types: Record<string, string> = {}
    for (const row of rows) {
      const name = row.COLUMN_NAME || row.column_name
      const type = row.COLUMN_TYPE || row.column_type
      const comment = row.COLUMN_COMMENT ?? row.column_comment
      if (name && type && String(type).trim()) {
        types[name] = String(type).trim()
      }
      if (name && comment && String(comment).trim()) {
        comments[name] = String(comment).trim()
      }
    }
    columnComments.value = comments
    columnTypes.value = types
  } catch {
    // Silently fail — comments are optional
  }
}

function clearError() {
  error.value = null
}

async function loadTableData() {
  if (!activeTab.value || activeTab.value.type !== 'tableData') {return}
  const tab = activeTab.value
  await loadTableDataForTab(tab.connectionId, tab.tableName || '')
}

async function loadTableDataForTab(connId: string, table: string) {
  tableLoading.value = true
  try {
    // Get dbName from the active tab
    const tab = db.activeTab.value
    const dbName = tab?.dbName

    // Fetch column comments (async, don't block data loading)
    fetchColumnComments(connId, table, dbName)

    // If filters are active, use filtered query
    if (filterApplied.value && activeFilters.value.length > 0) {
      const filterPayload = JSON.parse(JSON.stringify({
        connectionId: connId,
        tableName: table,
        filters: activeFilters.value,
        limit: pageSize.value,
        offset: (currentPage.value - 1) * pageSize.value,
        dbName,
      }))
      const result = await getTauriAPI().dbGetTablesFiltered(filterPayload)
      if (result?.success) {
        resultRows.value = (result.rows as Record<string, unknown>[]) || []
        resultTotal.value = result.total || 0
      } else {
        toast.error('筛选查询失败: ' + (result?.error || '未知错误'))
      }
    } else {
      const result = await getTauriAPI().dbGetTableDataFiltered({
        connId, table, pageSize: pageSize.value, offset: (currentPage.value - 1) * pageSize.value, dbName,
        sortColumn: activeSort.value?.column, sortDirection: activeSort.value?.direction
      })
      // dbGetTableData 返回 { success, rows, total }
      if (result && typeof result === 'object' && 'rows' in result) {
        if ((result as any).success) {
          resultRows.value = (result as any).rows || []
          resultTotal.value = (result as any).total || 0
        } else {
          toast.error('加载表数据失败: ' + ((result as any).error || '未知错误'))
        }
      } else if (Array.isArray(result)) {
        // 兼容旧版直接返回数组的情况
        resultRows.value = result
        resultTotal.value = result.length
      } else {
        // Fallback to raw query
        // SECURITY: Sanitize table name to prevent SQL injection
        const safeTable = table.replace(/`/g, '``')
        const tableRef = dbName
          ? `\`${dbName.replace(/`/g, '``')}\`.\`${safeTable}\``
          : `\`${safeTable}\``
        const rows = await getTauriAPI().dbQuery(connId, `SELECT * FROM ${tableRef} LIMIT ${pageSize.value} OFFSET ${(currentPage.value - 1) * pageSize.value}`)
        let dataRows: Record<string, unknown>[] = []
        if (rows && typeof rows === 'object' && 'rows' in rows) {
          dataRows = (rows as any).success ? ((rows as any).rows as Record<string, unknown>[]) || [] : []
        } else if (Array.isArray(rows)) {
          dataRows = rows as Record<string, unknown>[]
        }
        resultRows.value = dataRows
        resultTotal.value = dataRows.length
      }
    }
  } catch (e: any) {
    toast.error('加载表数据失败: ' + (e?.message || '未知错误'))
  } finally {
    tableLoading.value = false
  }
}

function handleFilterApply(conditions: FilterCondition[]) {
  activeFilters.value = conditions
  filterApplied.value = true
  currentPage.value = 1 // Reset to first page when filter changes
  loadTableData()
}

function handleFilterClear() {
  activeFilters.value = []
  filterApplied.value = false
  activeSort.value = null
  currentPage.value = 1
  loadTableData()
}

async function handleSort(column: string, direction: 'asc' | 'desc') {
  activeSort.value = column ? { column, direction } : null
  currentPage.value = 1
  await loadTableData()
}

function handlePrevPage() {
  if (currentPage.value > 1) {
    currentPage.value--
    loadTableData()
  }
}

function handleNextPage() {
  currentPage.value++
  loadTableData()
}

function handlePageSizeChange(size: number) {
  pageSize.value = size
  currentPage.value = 1
  loadTableData()
}

function handleJumpPage(page: number) {
  currentPage.value = page
  loadTableData()
}

// ============ Table Row CRUD ============

const tablePrimaryKeyColumns = ref<string[]>([])

async function loadTablePrimaryKeys() {
  if (!activeTab.value || activeTab.value.type !== 'tableData') {return}
  const tab = activeTab.value
  try {
    const res = await getTauriAPI().dbGetTablePrimaryKeys(tab.connectionId, tab.tableName || '', tab.dbName || '')
    if (res?.success && res.primaryKeys) {
      tablePrimaryKeyColumns.value = res.primaryKeys
    } else {
      tablePrimaryKeyColumns.value = []
    }
  } catch {
    tablePrimaryKeyColumns.value = []
  }
}

async function handleUpdateRow(index: number, oldRow: Record<string, unknown>, newRow: Record<string, unknown>) {
  if (!activeTab.value || activeTab.value.type !== 'tableData') {return}
  const tab = activeTab.value
  try {
    const plainOld = sanitizeForDB(oldRow)
    const plainNew = sanitizeForDB(newRow)
    const res = await getTauriAPI().dbUpdateTableRow(tab.connectionId, tab.tableName || '', plainOld!, plainNew!, tab.dbName)
    if (res?.success) {
      return true
    } else {
      toast.error('更新失败: ' + (res?.error || '未知错误'))
      return false
    }
  } catch (e: any) {
    toast.error('更新失败: ' + (e?.message || '未知错误'))
    return false
  }
}

async function handleBatchUpdate(updates: Array<{ oldRow: Record<string, unknown>; newRow: Record<string, unknown> }>) {
  let successCount = 0
  let failCount = 0
  for (const { oldRow, newRow } of updates) {
    const ok = await handleUpdateRow(0, oldRow, newRow)
    if (ok) {successCount++}
    else {failCount++}
  }
  if (successCount > 0) {
    toast.success(`已保存 ${successCount} 行${failCount > 0 ? `，${failCount} 行失败` : ''}`)
    await loadTableData()
  }
  if (failCount > 0 && successCount === 0) {
    toast.error('保存失败')
  }
}

async function handleInsertRow(row: Record<string, unknown>) {
  if (!activeTab.value || activeTab.value.type !== 'tableData') {return}
  const tab = activeTab.value
  try {
    const plainRow = sanitizeForDB(row)
    const res = await getTauriAPI().dbInsertTableRow(tab.connectionId, tab.tableName || '', plainRow!, tab.dbName)
    if (res?.success) {
      toast.success('行已插入')
      // Reload data to include new row
      await loadTableData()
    } else {
      toast.error('插入失败: ' + (res?.error || '未知错误'))
    }
  } catch (e: any) {
    toast.error('插入失败: ' + (e?.message || '未知错误'))
  }
}

async function handleDeleteRow(row: Record<string, unknown>, _index: number) {
  if (!activeTab.value || activeTab.value.type !== 'tableData') {return}
  // 删除不可逆，先确认再执行
  const pk = tablePrimaryKeyColumns.value.length
    ? tablePrimaryKeyColumns.value.map(k => `${k}=${formatCellForConfirm(row[k])}`).join(', ')
    : JSON.stringify(row).slice(0, 80)
  showConfirm(
    '删除确认',
    `确定要删除这行数据吗？此操作不可撤销。\n\n定位条件：${pk}`,
    () => doDeleteRow(row),
    true
  )
}

function formatCellForConfirm(v: unknown): string {
  if (v === null || v === undefined) {return 'NULL'}
  const s = typeof v === 'object' ? JSON.stringify(v) : String(v)
  return s.length > 40 ? s.slice(0, 40) + '…' : s
}

/** 批量删除：一次确认后逐行执行，汇总结果 */
function handleDeleteRows(rows: Record<string, unknown>[]) {
  if (!rows.length) {return}
  showConfirm(
    '批量删除确认',
    `确定要删除选中的 ${rows.length} 行数据吗？此操作不可撤销。\n\n删除将逐行执行，失败的行会单独报告。`,
    async () => {
      let ok = 0
      const errors: string[] = []
      for (const row of rows) {
        const success = await doDeleteRow(row, true)
        if (success) {ok++} else {errors.push(JSON.stringify(row).slice(0, 60))}
      }
      if (errors.length) {
        toast.error(`成功 ${ok} 行，失败 ${errors.length} 行`)
      } else {
        toast.success(`已删除 ${ok} 行`)
      }
      await loadTableData()
    },
    true
  )
}

/** 实际执行单行删除；quiet=true 时不弹 toast、不刷新（由调用方汇总处理） */
async function doDeleteRow(row: Record<string, unknown>, quiet = false): Promise<boolean> {
  if (!activeTab.value || activeTab.value.type !== 'tableData') {return false}
  const tab = activeTab.value
  try {
    const plainRow = sanitizeForDB(row)
    const res = await getTauriAPI().dbDeleteTableRow(tab.connectionId, tab.tableName || '', plainRow!, tab.dbName)
    if (res?.success) {
      if (!quiet) {
        toast.success('行已删除')
        await loadTableData()
      }
      return true
    }
    if (!quiet) {toast.error('删除失败: ' + (res?.error || '未知错误'))}
    return false
  } catch (e: any) {
    if (!quiet) {toast.error('删除失败: ' + (e?.message || '未知错误'))}
    return false
  }
}

// Watch active tab changes to load data
watch(() => db.activeTabIndex.value, () => {
  if (activeTab.value?.type === 'tableData') {
    const tab = activeTab.value
    // Clear filters when switching to a new table tab
    if (activeFilters.value.length > 0) {
      activeFilters.value = []
      filterApplied.value = false
    }
    activeSort.value = null
    currentPage.value = 1
    if (tab.tableName) {
      loadTableDataForTab(tab.connectionId, tab.tableName)
      loadTablePrimaryKeys()
    }
  }
})

// Redis console
async function executeRedis() {
  if (!redisCommand.value.trim() || !activeTab.value) {return}

  const cmd = redisCommand.value.trim()
  redisMessages.value.push({ type: 'input', prefix: '> ', content: cmd })
  // Push to history (dedupe consecutive duplicates)
  if (redisHistory.value[redisHistory.value.length - 1] !== cmd) {
    redisHistory.value.push(cmd)
    if (redisHistory.value.length > 50) {redisHistory.value.shift()}
  }
  redisHistoryIndex.value = -1
  redisCommand.value = ''
  redisExecuting.value = true

  try {
    if (!activeTab.value) {return}
    const connId = activeTab.value.connectionId
    const result = await getTauriAPI().dbRedisExec(connId, activeTab.value.redisDbIndex || 0, cmd)
    if (result?.success) {
      const output = typeof result.result === 'object' ? JSON.stringify(result.result, null, 2) : String(result.result ?? '')
      redisMessages.value.push({ type: 'output', prefix: '', content: output })
    } else {
      redisMessages.value.push({ type: 'error', prefix: 'ERR ', content: result?.error || '命令执行失败' })
    }
  } catch (e: any) {
    redisMessages.value.push({
      type: 'error',
      prefix: 'ERR ',
      content: e?.message || '命令执行失败'
    })
  } finally {
    redisExecuting.value = false
    // Scroll to bottom
    nextTick(() => {
      if (redisOutputRef.value) {
        redisOutputRef.value.scrollTop = redisOutputRef.value.scrollHeight
      }
    })
  }
}

// Redis command history navigation (↑/↓)
function redisHistoryUp() {
  if (redisHistory.value.length === 0) {return}
  if (redisHistoryIndex.value === -1) {
    redisHistoryIndex.value = redisHistory.value.length - 1
  } else if (redisHistoryIndex.value > 0) {
    redisHistoryIndex.value--
  }
  redisCommand.value = redisHistory.value[redisHistoryIndex.value] || ''
}

function redisHistoryDown() {
  if (redisHistoryIndex.value === -1) {return}
  if (redisHistoryIndex.value < redisHistory.value.length - 1) {
    redisHistoryIndex.value++
    redisCommand.value = redisHistory.value[redisHistoryIndex.value] || ''
  } else {
    redisHistoryIndex.value = -1
    redisCommand.value = ''
  }
}

onMounted(async () => {
  await db.loadConnections()
  treeLoading.value = false
})

// Auto-open RedisManager when a Redis connection is selected
watch(() => db.activeConnection.value, (conn) => {
  if (conn?.type === 'redis' && db.tabs.value.length === 0) {
    db.openRedisManagerTab(conn.id, conn.name)
  } else if (conn?.type === 'elasticsearch' && db.tabs.value.length === 0) {
    db.openEsManagerTab(conn.id, conn.name)
  }
})
</script>

<style scoped>
/* ===== Navicat 风格图标工具条：图标在上、文字在下 ===== */
.ng-toolbar {
  background: color-mix(in oklab, var(--color-base-200) 72%, transparent);
  backdrop-filter: blur(12px);
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 12%, transparent);
  box-shadow: inset 0 -1px 0 0 color-mix(in oklab, var(--color-base-100) 60%, transparent);
}
.ng-tool {
  display: inline-flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-width: 60px;
  padding: 5px 10px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: color-mix(in oklab, var(--color-base-content) 75%, transparent);
  font-size: 10.5px;
  line-height: 1.2;
  white-space: nowrap;
  cursor: pointer;
  transition: background 0.12s, color 0.12s, border-color 0.12s;
}
.ng-tool:hover {
  background: color-mix(in oklab, var(--color-primary) 10%, transparent);
  border-color: color-mix(in oklab, var(--color-primary) 25%, transparent);
  color: var(--color-primary);
  box-shadow: 0 1px 2px color-mix(in oklab, #000 6%, transparent);
}
.ng-tool-on {
  background: color-mix(in oklab, var(--color-primary) 14%, transparent);
  border-color: color-mix(in oklab, var(--color-primary) 35%, transparent);
  color: var(--color-primary);
  box-shadow: inset 0 1px 0 color-mix(in oklab, white 10%, transparent);
}
.ng-tool-sep {
  width: 1px;
  margin: 6px 6px;
  background: color-mix(in oklab, var(--color-base-content) 14%, transparent);
  flex-shrink: 0;
}
/* 「返回」按钮仅移动端显示。
   不能靠 Tailwind 的 md:hidden —— .ng-tool 的 display 在本文件后面定义会覆盖它 */
.ng-tool-mobile { display: none; }
@media (max-width: 767px) {
  .ng-tool-mobile { display: inline-flex; }
}

/* ===== Navicat 风格页签：激活页白底 + 顶部高亮线 ===== */
.ng-tabbar {
  display: flex;
  align-items: flex-end;
  gap: 1px;
  padding: 3px 4px 0;
  background: var(--color-base-200);
  border-bottom: 1px solid color-mix(in oklab, var(--color-base-content) 12%, transparent);
  overflow-x: auto;
}
.ng-tabitem {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 96px;
  max-width: 210px;
  padding: 5px 6px 5px 10px;
  border: 1px solid color-mix(in oklab, var(--color-base-content) 12%, transparent);
  border-bottom: 0;
  border-radius: 5px 5px 0 0;
  background: color-mix(in oklab, var(--color-base-content) 6%, var(--color-base-100));
  color: color-mix(in oklab, var(--color-base-content) 60%, transparent);
  font-size: 11.5px;
  cursor: pointer;
  position: relative;
  transition: background 0.12s, color 0.12s;
}
.ng-tabitem:hover { color: var(--color-base-content); background: color-mix(in oklab, var(--color-primary) 8%, var(--color-base-100)); }
/* 激活页：白底、文字加深、顶部 2px 主色高亮线（用 ::before 画） */
.ng-tabitem-on {
  background: var(--color-base-100);
  color: var(--color-base-content);
  font-weight: 600;
  border-color: color-mix(in oklab, var(--color-base-content) 12%, transparent);
}
.ng-tabitem-on::before {
  content: '';
  position: absolute;
  left: -1px; right: -1px; top: -1px;
  height: 2px;
  border-radius: 5px 5px 0 0;
  background: var(--color-primary);
}
.ng-tabclose {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  border: 0;
  border-radius: 3px;
  background: transparent;
  color: color-mix(in oklab, var(--color-base-content) 40%, transparent);
  cursor: pointer;
  opacity: 0;
  transition: opacity 0.12s, background 0.12s, color 0.12s;
}
.ng-tabitem:hover .ng-tabclose { opacity: 1; }
.ng-tabclose:hover { background: color-mix(in oklab, var(--color-error) 14%, transparent); color: var(--color-error); }

/* ===== Navicat 风格小图标（表数据工具栏）：同色系，避免花花绿绿 ===== */
.ng-tbi-grid { color: #3d8ec9; }
.ng-tbi-query { color: #3d8ec9; }
.ng-tbi-copy { color: #3d8ec9; }

/* ===== 底部 SQL 预览栏：最多 3 行可换行，长 SQL 不再被单行截断 ===== */
.ng-sqlbar {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 5px 10px;
  border-top: 1px solid color-mix(in oklab, var(--color-base-content) 10%, transparent);
  background: var(--color-base-200);
  max-height: 58px;
  overflow: hidden;
}
.ng-sqlbar-icon {
  flex-shrink: 0;
  margin-top: 2px;
  color: color-mix(in oklab, var(--color-base-content) 40%, transparent);
}
.ng-sqlbar-code {
  flex: 1;
  min-width: 0;
  font-family: ui-monospace, 'SF Mono', Menlo, monospace;
  font-size: 10.5px;
  line-height: 1.55;
  color: color-mix(in oklab, var(--color-base-content) 60%, transparent);
  white-space: pre-wrap;
  word-break: break-all;
  overflow: hidden;
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
}
.ng-sqlbar-copy {
  flex-shrink: 0;
  width: 18px;
  height: 18px;
  display: flex;
  align-items: center;
  justify-content: center;
  border: 0;
  border-radius: 3px;
  background: transparent;
  color: color-mix(in oklab, var(--color-base-content) 40%, transparent);
  cursor: pointer;
}
.ng-sqlbar-copy:hover {
  background: color-mix(in oklab, var(--color-primary) 12%, transparent);
  color: var(--color-primary);
}

/* ===== 连接树：Navicat 风格分组数量徽标 ===== */
:deep(.tree-count) {
  display: inline-flex;
  align-items: center;
  padding: 0 6px;
  height: 16px;
  border-radius: 8px;
  background: color-mix(in oklab, var(--color-base-content) 9%, transparent);
  color: color-mix(in oklab, var(--color-base-content) 55%, transparent);
  font-size: 10px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.db-empty { animation: dbEmptyIn .32s ease both; }
@keyframes dbEmptyIn { from { opacity: 0; transform: translateY(8px); } to { opacity: 1; transform: none; } }
.db-empty .w-20 { animation: dbEmptyFloat 3.2s ease-in-out infinite; }
@keyframes dbEmptyFloat { 0%, 100% { transform: translateY(0); } 50% { transform: translateY(-4px); } }
@media (prefers-reduced-motion: reduce) { .db-empty, .db-empty .w-20 { animation: none; } }
</style>
