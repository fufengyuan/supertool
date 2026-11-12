<template>
  <div class="flex flex-col overflow-y-auto flex-1 select-none text-sm">
    <!-- Search box（Navicat 风格：白底细边框，非灰块填充） -->
    <div class="relative px-2.5 py-2">
      <div class="tree-search relative flex items-center">
        <SvgIcon name="search" size="13" class="absolute left-2.5 text-base-content/35 pointer-events-none" />
        <input
          v-model="searchQuery"
          class="w-full h-7 pl-7 pr-7 text-[12px] bg-base-100 border border-base-content/15 rounded-md outline-none transition-colors focus:border-primary"
          placeholder="搜索对象..."
          @focus="onSearchFocus"
        />
        <button
          v-if="searchQuery"
          class="absolute right-1.5 w-4 h-4 flex items-center justify-center rounded text-base-content/40 hover:text-base-content hover:bg-base-200 transition-colors"
          title="清除"
          @click="searchQuery = ''"
        ><SvgIcon name="x" size="11" /></button>
      </div>
    </div>

    <div v-if="sortedConnections.length === 0" class="flex flex-col items-center justify-center gap-3 py-10 px-4 text-base-content/50">
      <div class="w-14 h-14 rounded-2xl bg-base-200 border border-base-content/10 flex items-center justify-center">
        <SvgIcon name="database" size="28" stroke-width="1.5" class="text-base-content/30" />
      </div>
      <p class="text-sm m-0">暂无数据库连接</p>
      <button @click="$emit('add-connection')" class="btn btn-primary btn-sm gap-1.5 mt-1">
        <SvgIcon name="plus" size="14" /> 添加连接
      </button>
    </div>

    <div v-for="conn in sortedConnections" :key="conn.id">
      <!-- Connection node -->
      <div
        class="tree-row flex items-center gap-1.5 px-2.5 py-1 rounded-md cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
        :class="{ 'bg-primary/10 text-primary font-medium': activeConnectionId === conn.id }"
        @click="$emit('toggle', conn.id); $emit('select', conn.id)"
        @contextmenu.prevent="onConnContext($event, conn)"
      >
        <SvgIcon :name="isConnectionExpanded(conn.id) ? 'chevronDown' : 'chevronRight'" size="14" class="text-base-content/30 flex-shrink-0" />
        <SvgIcon :name="conn.type === 'redis' ? 'key' : (conn.type === 'sqlite' ? 'file' : 'database')" size="14" class="flex-shrink-0" :class="conn.type === 'redis' ? 'text-red-500' : 'text-primary'" />
        <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="conn.name">{{ conn.name }}</span>
        <span v-if="conn.requiresApproval" class="flex-shrink-0 text-xs" title="SQL 执行审核已开启"><SvgIcon name="lock" size="12" class="text-base-content/40" /></span>
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md opacity-0 group-hover:opacity-70 hover:!opacity-100 hover:bg-base-300 transition-all"
          @click.stop="$emit('edit', conn)"
          title="编辑"
        ><SvgIcon name="pencil" size="12" class="text-base-content/50" /></button>
        <button
          class="w-6 h-6 flex items-center justify-center rounded-md opacity-0 group-hover:opacity-70 hover:!opacity-100 hover:!bg-red-50 dark:hover:!bg-red-900/20 hover:!text-red-500 transition-all"
          @click.stop="$emit('delete', conn.id)"
          title="删除"
        ><SvgIcon name="trash" size="12" class="text-base-content/50 hover:!text-red-500" /></button>
      </div>

      <Transition
        enter-from-class="opacity-0 max-h-0"
        enter-to-class="opacity-100 max-h-[1000px]"
        enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
        leave-from-class="opacity-100 max-h-[1000px]"
        leave-to-class="opacity-0 max-h-0"
        leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
      >
        <div v-show="isConnectionExpanded(conn.id)" class="tree-indent ml-3 pl-1.5 border-l border-base-content/10">
          <!-- Redis: database -> path-based folder tree -->
          <template v-if="conn.type === 'redis'">
            <div v-if="loadingRedisDatabases[conn.id]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
              <span class="loading loading-spinner loading-xs"></span> 加载中...
            </div>
            <template v-else>
              <div
                v-for="redisDb in getFilteredRedisDatabases(conn.id)"
                :key="redisDb.db"
              >
                <!-- Redis DB node -->
                <div
                  class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                  @click.stop="onToggleRedisDatabase(conn.id, redisDb.db)"
                  @contextmenu.prevent="onRedisDatabaseContext($event, conn, redisDb.db)"
                >
                  <SvgIcon :name="isRedisDatabaseExpanded(conn.id, redisDb.db) ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                  <SvgIcon name="archive" size="12" class="text-orange-500 flex-shrink-0" />
                  <span class="flex-1 truncate text-sm leading-tight min-w-0">db{{ redisDb.db }}</span>
                  <span class="text-xs text-base-content/40 tabular-nums flex-shrink-0">{{ redisDb.keys }} keys</span>
                </div>

                <!-- Redis DB children: path-based folder tree -->
                <Transition
                  enter-from-class="opacity-0 max-h-0"
                  enter-to-class="opacity-100 max-h-[1000px]"
                  enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                  leave-from-class="opacity-100 max-h-[1000px]"
                  leave-to-class="opacity-0 max-h-0"
                  leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                >
                  <div v-show="isRedisDatabaseExpanded(conn.id, redisDb.db)" class="tree-indent ml-3 pl-1.5 border-l border-base-content/10">
                    <div v-if="loadingRedisKeyTrees[redisDbKey(conn.id, redisDb.db)]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                      <span class="loading loading-spinner loading-xs"></span> 加载中...
                    </div>
                    <template v-else-if="redisKeyTrees[redisDbKey(conn.id, redisDb.db)]">
                      <!-- Render root-level folder nodes -->
                      <RedisFolderNode
                        v-for="child in getRedisRootNodes(conn.id, redisDb.db)"
                        :key="child.segment"
                        :node="child"
                        :conn="conn"
                        :db-index="redisDb.db"
                        :parent-path="''"
                        @open-key="(k: string, b?: string | null) => onOpenRedisKey(conn.id, redisDb.db, k, b)"
                        @folder-context="onRedisFolderContext"
                        @key-context="onRedisKeyContext"
                        @toggle-folder="(path, expanded) => onToggleRedisFolder(conn.id, redisDb.db, path, expanded)"
                      />
                      <!-- Load More button -->
                      <div v-if="redisDbHasMore[redisDbKey(conn.id, redisDb.db)]" class="flex justify-center py-1">
                        <button @click.stop="loadMoreRedisKeys(conn.id, redisDb.db)" class="btn btn-ghost btn-sm btn-xs">
                          <span v-if="loadingRedisKeyTrees[redisDbKey(conn.id, redisDb.db)]">加载中...</span>
                          <span v-else>加载更多</span>
                        </button>
                      </div>
                    </template>
                    <div v-else class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配键' : '无键' }}</div>
                  </div>
                </Transition>
              </div>
            </template>
          </template>

          <!-- Elasticsearch: index list -->
          <template v-else-if="conn.type === 'elasticsearch'">
            <div v-if="loadingEsIndices[conn.id]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
              <span class="loading loading-spinner loading-xs"></span> 加载中...
            </div>
            <template v-else>
              <div v-if="getFilteredEsIndices(conn.id).length === 0" class="px-3 py-2 text-xs text-base-content/40 italic">
                {{ searchQuery ? '无匹配索引' : '无索引' }}
              </div>
              <div
                v-for="idx in getFilteredEsIndices(conn.id)"
                :key="idx.index"
                class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                @click.stop="onSelectEsIndex(conn.id, idx.index)"
                @contextmenu.prevent="onEsIndexContext($event, conn, idx.index)"
                :title="idx.index"
              >
                <span class="w-1.5 h-1.5 rounded-full shrink-0"
                  :class="idx.health === 'green' ? 'bg-success' : idx.health === 'yellow' ? 'bg-warning' : idx.health === 'red' ? 'bg-error' : 'bg-base-content/30'"></span>
                <span class="flex-1 truncate text-sm leading-tight min-w-0 font-medium">{{ idx.index }}</span>
              </div>
            </template>
          </template>

          <!-- MySQL / PostgreSQL: database list -->
          <template v-else-if="conn.type === 'mysql' || conn.type === 'postgresql'">
            <!-- Loading databases -->
            <div v-if="loadingDatabases[conn.id]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
              <span class="loading loading-spinner loading-xs"></span> 加载中...
            </div>

            <!-- Database list -->
            <template v-else>
              <div
                v-for="dbName in getFilteredDatabases(conn.id)"
                :key="dbName"
              >
                <!-- Database node -->
                <div
                  class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                  @click.stop="onToggleDatabase(conn.id, dbName)"
                  @contextmenu.prevent="onDatabaseContext($event, conn, dbName)"
                >
                  <SvgIcon :name="isDatabaseExpanded(conn.id, dbName) ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                  <SvgIcon name="folder" size="12" class="text-blue-500 flex-shrink-0" />
                  <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="dbName">{{ dbName }}</span>
                </div>

                <!-- Database children: PostgreSQL 多一层 schema -->
                <Transition
                  enter-from-class="opacity-0 max-h-0"
                  enter-to-class="opacity-100 max-h-[1000px]"
                  enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                  leave-from-class="opacity-100 max-h-[1000px]"
                  leave-to-class="opacity-0 max-h-0"
                  leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                >
                  <div v-show="isDatabaseExpanded(conn.id, dbName)" class="tree-indent ml-3 pl-1.5 border-l border-base-content/10">
                    <template v-if="conn.type === 'postgresql'">
                      <!-- 加载 schema -->
                      <div v-if="loadingSchemas[dbKey(conn.id, dbName)]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                        <span class="loading loading-spinner loading-xs"></span> 加载中...
                      </div>

                      <template v-else>
                        <div v-for="schema in getFilteredSchemas(conn.id, dbName)" :key="schema">
                          <!-- Schema node -->
                          <div
                            class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                            @click.stop="onToggleSchema(conn.id, dbName, schema)"
                          >
                            <SvgIcon
                              :name="isSchemaNodeExpanded(conn.id, dbName, schema) ? 'chevronDown' : 'chevronRight'"
                              size="12" class="text-base-content/30 flex-shrink-0"
                            />
                            <SvgIcon name="folder" size="12" class="text-amber-500 flex-shrink-0" />
                            <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="schema">{{ schema }}</span>
                          </div>

                          <!-- Schema children: Tables + Views -->
                          <Transition
                            enter-from-class="opacity-0 max-h-0"
                            enter-to-class="opacity-100 max-h-[1000px]"
                            enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                            leave-from-class="opacity-100 max-h-[1000px]"
                            leave-to-class="opacity-0 max-h-0"
                            leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                          >
                            <div
                              v-show="isSchemaNodeExpanded(conn.id, dbName, schema)"
                              class="tree-indent ml-3 pl-1.5 border-l border-base-content/10"
                            >
                              <!-- Tables folder -->
                              <div
                                class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                                @click.stop="onToggleSchemaTables(conn.id, dbName, schema)"
                                @contextmenu.prevent="onFolderContext($event, conn)"
                              >
                                <SvgIcon :name="areDbTablesExpanded(conn.id, dbName, schema) ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                                <SvgIcon name="grid" size="12" class="text-green-600 flex-shrink-0" />
                                <span class="flex-1 truncate text-sm leading-tight min-w-0 font-semibold">表</span>
                                <span v-if="dbTables[dbKey(conn.id, dbName, schema)] !== undefined" class="tree-count flex-shrink-0 ml-auto">
                                  {{ dbTables[dbKey(conn.id, dbName, schema)]?.length ?? 0 }}
                                </span>
                              </div>

                              <!-- Tables list -->
                              <Transition
                                enter-from-class="opacity-0 max-h-0"
                                enter-to-class="opacity-100 max-h-[1000px]"
                                enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                                leave-from-class="opacity-100 max-h-[1000px]"
                                leave-to-class="opacity-0 max-h-0"
                                leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                              >
                                <div v-show="areDbTablesExpanded(conn.id, dbName, schema)" class="ml-2 pl-1">
                                  <div v-if="loadingTables[dbKey(conn.id, dbName, schema)]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                                    <span class="loading loading-spinner loading-xs"></span> 加载中...
                                  </div>
                                  <div v-else-if="(getFilteredTables(conn.id, dbName, schema).length ?? 0) === 0" class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配表' : '无表' }}</div>
                                  <div
                                    v-for="table in getFilteredTables(conn.id, dbName, schema)"
                                    :key="table"
                                    class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                                    :class="{ 'bg-primary/5': selectedTable === table && activeConnectionId === conn.id }"
                                    @dblclick.stop="onSelectTable(conn.id, table, dbName, schema)"
                                    @contextmenu.prevent="onTableContext($event, conn, table, dbName, schema)"
                                  >
                                    <SvgIcon name="file" size="12" class="text-base-content/40 flex-shrink-0" />
                                    <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="getTableTooltip(conn.id, table)">{{ table }}</span>
                                    <span v-if="getTableComment(conn.id, table)" class="text-xs text-base-content/40 ml-1 truncate hidden sm:inline max-w-[120px]">{{ getTableComment(conn.id, table) }}</span>
                                  </div>
                                </div>
                              </Transition>

                              <!-- Views folder -->
                              <div
                                class="tree-row tree-group-gap flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                                @click.stop="onToggleSchemaViews(conn.id, dbName, schema)"
                                @contextmenu.prevent="onFolderContext($event, conn)"
                              >
                                <SvgIcon :name="areDbViewsExpanded(conn.id, dbName, schema) ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                                <SvgIcon name="eye" size="12" class="text-purple-500 flex-shrink-0" />
                                <span class="flex-1 truncate text-sm leading-tight min-w-0 font-semibold">视图</span>
                                <span v-if="dbViews[dbKey(conn.id, dbName, schema)] !== undefined" class="tree-count flex-shrink-0 ml-auto">
                                  {{ dbViews[dbKey(conn.id, dbName, schema)]?.length ?? 0 }}
                                </span>
                              </div>

                              <!-- Views list -->
                              <Transition
                                enter-from-class="opacity-0 max-h-0"
                                enter-to-class="opacity-100 max-h-[1000px]"
                                enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                                leave-from-class="opacity-100 max-h-[1000px]"
                                leave-to-class="opacity-0 max-h-0"
                                leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                              >
                                <div v-show="areDbViewsExpanded(conn.id, dbName, schema)" class="ml-2 pl-1">
                                  <div v-if="loadingViews[dbKey(conn.id, dbName, schema)]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                                    <span class="loading loading-spinner loading-xs"></span> 加载中...
                                  </div>
                                  <div v-else-if="(getFilteredViews(conn.id, dbName, schema).length ?? 0) === 0" class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配视图' : '无视图' }}</div>
                                  <div
                                    v-for="view in getFilteredViews(conn.id, dbName, schema)"
                                    :key="view"
                                    class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                                    @click.stop="onSelectTable(conn.id, view, dbName, schema)"
                                    @contextmenu.prevent="onViewContext($event, conn, view, dbName, schema)"
                                  >
                                    <SvgIcon name="file" size="12" class="text-purple-500/60 flex-shrink-0" />
                                    <span class="flex-1 truncate text-sm leading-tight min-w-0">{{ view }}</span>
                                  </div>
                                </div>
                              </Transition>
                            </div>
                          </Transition>
                        </div>
                      </template>
                    </template>

                    <template v-else>
                    <!-- Tables folder -->
                    <div
                      class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                      @click.stop="onToggleDbTables(conn.id, dbName)"
                      @contextmenu.prevent="onFolderContext($event, conn)"
                    >
                      <SvgIcon :name="areDbTablesExpanded(conn.id, dbName) ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                      <SvgIcon name="grid" size="12" class="text-green-600 flex-shrink-0" />
                      <span class="flex-1 truncate text-sm leading-tight min-w-0 font-semibold">表</span>
                      <span v-if="dbTables[dbKey(conn.id, dbName)] !== undefined" class="tree-count flex-shrink-0 ml-auto">
                        {{ dbTables[dbKey(conn.id, dbName)]?.length ?? 0 }}
                      </span>
                    </div>

                    <!-- Tables list -->
                    <Transition
                      enter-from-class="opacity-0 max-h-0"
                      enter-to-class="opacity-100 max-h-[1000px]"
                      enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                      leave-from-class="opacity-100 max-h-[1000px]"
                      leave-to-class="opacity-0 max-h-0"
                      leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                    >
                      <div v-show="areDbTablesExpanded(conn.id, dbName)" class="ml-2 pl-1">
                        <div v-if="loadingTables[dbKey(conn.id, dbName)]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                          <span class="loading loading-spinner loading-xs"></span> 加载中...
                        </div>
                        <div v-else-if="(getFilteredTables(conn.id, dbName).length ?? 0) === 0" class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配表' : '无表' }}</div>
                        <div
                          v-for="table in getFilteredTables(conn.id, dbName)"
                          :key="table"
                          class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                          :class="{ 'bg-primary/5': selectedTable === table && activeConnectionId === conn.id }"
                          @dblclick.stop="onSelectTable(conn.id, table, dbName)"
                          @contextmenu.prevent="onTableContext($event, conn, table, dbName)"
                        >
                          <SvgIcon name="file" size="12" class="text-base-content/40 flex-shrink-0" />
                          <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="getTableTooltip(conn.id, table)">{{ table }}</span>
                          <span v-if="getTableComment(conn.id, table)" class="text-xs text-base-content/40 ml-1 truncate hidden sm:inline max-w-[120px]">{{ getTableComment(conn.id, table) }}</span>
                        </div>
                      </div>
                    </Transition>

                    <!-- Views folder -->
                    <div
                      class="tree-row tree-group-gap flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                      @click.stop="onToggleDbViews(conn.id, dbName)"
                      @contextmenu.prevent="onFolderContext($event, conn)"
                    >
                      <SvgIcon :name="areDbViewsExpanded(conn.id, dbName) ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                      <SvgIcon name="eye" size="12" class="text-purple-500 flex-shrink-0" />
                      <span class="flex-1 truncate text-sm leading-tight min-w-0 font-semibold">视图</span>
                      <span v-if="dbViews[dbKey(conn.id, dbName)] !== undefined" class="tree-count flex-shrink-0 ml-auto">
                        {{ dbViews[dbKey(conn.id, dbName)]?.length ?? 0 }}
                      </span>
                    </div>

                    <!-- Views list -->
                    <Transition
                      enter-from-class="opacity-0 max-h-0"
                      enter-to-class="opacity-100 max-h-[1000px]"
                      enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                      leave-from-class="opacity-100 max-h-[1000px]"
                      leave-to-class="opacity-0 max-h-0"
                      leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                    >
                      <div v-show="areDbViewsExpanded(conn.id, dbName)" class="ml-2 pl-1">
                        <div v-if="loadingViews[dbKey(conn.id, dbName)]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                          <span class="loading loading-spinner loading-xs"></span> 加载中...
                        </div>
                        <div v-else-if="(getFilteredViews(conn.id, dbName).length ?? 0) === 0" class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配视图' : '无视图' }}</div>
                        <div
                          v-for="view in getFilteredViews(conn.id, dbName)"
                          :key="view"
                          class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                          @click.stop="onSelectTable(conn.id, view, dbName)"
                          @contextmenu.prevent="onViewContext($event, conn, view, dbName)"
                        >
                          <SvgIcon name="file" size="12" class="text-purple-500/60 flex-shrink-0" />
                          <span class="flex-1 truncate text-sm leading-tight min-w-0">{{ view }}</span>
                        </div>
                      </div>
                    </Transition>
                    </template>
                  </div>
                </Transition>
              </div>
            </template>
          </template>

          <!-- SQLite: single database node (file path) -->
          <template v-else-if="conn.type === 'sqlite'">
            <div>
              <div
                class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                @click.stop="onToggleDatabase(conn.id, 'sqlite_main')"
                @contextmenu.prevent="onDatabaseContext($event, conn, conn.path || 'main')"
              >
                <SvgIcon :name="isDatabaseExpanded(conn.id, 'sqlite_main') ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                <SvgIcon name="file" size="12" class="text-emerald-500 flex-shrink-0" />
                <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="conn.path || 'main'">{{ conn.path || 'main' }}</span>
              </div>

              <Transition
                enter-from-class="opacity-0 max-h-0"
                enter-to-class="opacity-100 max-h-[1000px]"
                enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                leave-from-class="opacity-100 max-h-[1000px]"
                leave-to-class="opacity-0 max-h-0"
                leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
              >
                <div v-show="isDatabaseExpanded(conn.id, 'sqlite_main')" class="tree-indent ml-3 pl-1.5 border-l border-base-content/10">
                  <!-- Tables folder -->
                  <div
                    class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                    @click.stop="onToggleDbTables(conn.id, 'sqlite_main')"
                    @contextmenu.prevent="onFolderContext($event, conn)"
                  >
                    <SvgIcon :name="areDbTablesExpanded(conn.id, 'sqlite_main') ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                    <SvgIcon name="grid" size="12" class="text-green-600 flex-shrink-0" />
                    <span class="flex-1 truncate text-sm leading-tight min-w-0 font-semibold">表</span>
                    <span v-if="dbTables[dbKey(conn.id, 'sqlite_main')] !== undefined" class="tree-count flex-shrink-0 ml-auto">
                      {{ dbTables[dbKey(conn.id, 'sqlite_main')]?.length ?? 0 }}
                    </span>
                  </div>

                  <Transition
                    enter-from-class="opacity-0 max-h-0"
                    enter-to-class="opacity-100 max-h-[1000px]"
                    enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                    leave-from-class="opacity-100 max-h-[1000px]"
                    leave-to-class="opacity-0 max-h-0"
                    leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                  >
                    <div v-show="areDbTablesExpanded(conn.id, 'sqlite_main')" class="ml-2 pl-1">
                      <div v-if="loadingTables[dbKey(conn.id, 'sqlite_main')]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                      <span class="loading loading-spinner loading-xs"></span> 加载中...
                    </div>
                      <div v-else-if="(getFilteredTables(conn.id, 'sqlite_main').length ?? 0) === 0" class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配表' : '无表' }}</div>
                      <div
                        v-for="table in getFilteredTables(conn.id, 'sqlite_main')"
                        :key="table"
                        class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                        :class="{ 'bg-primary/5': selectedTable === table && activeConnectionId === conn.id }"
                        @dblclick.stop="onSelectTable(conn.id, table, undefined)"
                        @contextmenu.prevent="onTableContext($event, conn, table, undefined)"
                      >
                        <SvgIcon name="file" size="12" class="text-base-content/40 flex-shrink-0" />
                        <span class="flex-1 truncate text-sm leading-tight min-w-0" :title="getTableTooltip(conn.id, table)">{{ table }}</span>
                        <span v-if="getTableComment(conn.id, table)" class="text-xs text-base-content/40 ml-1 truncate hidden sm:inline max-w-[120px]">{{ getTableComment(conn.id, table) }}</span>
                      </div>
                    </div>
                  </Transition>

                  <!-- Views folder -->
                  <div
                    class="tree-row tree-group-gap flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                    @click.stop="onToggleDbViews(conn.id, 'sqlite_main')"
                    @contextmenu.prevent="onFolderContext($event, conn)"
                  >
                    <SvgIcon :name="areDbViewsExpanded(conn.id, 'sqlite_main') ? 'chevronDown' : 'chevronRight'" size="12" class="text-base-content/30 flex-shrink-0" />
                    <SvgIcon name="eye" size="12" class="text-purple-500 flex-shrink-0" />
                    <span class="flex-1 truncate text-sm leading-tight min-w-0 font-semibold">视图</span>
                    <span v-if="dbViews[dbKey(conn.id, 'sqlite_main')] !== undefined" class="tree-count flex-shrink-0 ml-auto">
                      {{ dbViews[dbKey(conn.id, 'sqlite_main')]?.length ?? 0 }}
                    </span>
                  </div>

                  <Transition
                    enter-from-class="opacity-0 max-h-0"
                    enter-to-class="opacity-100 max-h-[1000px]"
                    enter-active-class="transition-all duration-[180ms] ease overflow-hidden"
                    leave-from-class="opacity-100 max-h-[1000px]"
                    leave-to-class="opacity-0 max-h-0"
                    leave-active-class="transition-all duration-[120ms] ease overflow-hidden"
                  >
                    <div v-show="areDbViewsExpanded(conn.id, 'sqlite_main')" class="ml-2 pl-1">
                      <div v-if="loadingViews[dbKey(conn.id, 'sqlite_main')]" class="flex items-center gap-2 px-3 py-2 text-xs text-base-content/50">
                      <span class="loading loading-spinner loading-xs"></span> 加载中...
                    </div>
                      <div v-else-if="(getFilteredViews(conn.id, 'sqlite_main').length ?? 0) === 0" class="px-3 py-2 text-xs text-base-content/40 italic">{{ searchQuery ? '无匹配视图' : '无视图' }}</div>
                      <div
                        v-for="view in getFilteredViews(conn.id, 'sqlite_main')"
                        :key="view"
                        class="tree-row flex items-center gap-1.5 px-2.5 py-[2px] rounded cursor-pointer hover:bg-base-200/70 transition-colors group whitespace-nowrap"
                        @click.stop="onSelectTable(conn.id, view, undefined)"
                        @contextmenu.prevent="onViewContext($event, conn, view, undefined)"
                      >
                        <SvgIcon name="file" size="12" class="text-purple-500/60 flex-shrink-0" />
                        <span class="flex-1 truncate text-sm leading-tight min-w-0">{{ view }}</span>
                      </div>
                    </div>
                  </Transition>
                </div>
              </Transition>
            </div>
          </template>
        </div>
      </Transition>
    </div>

    <!-- Context Menu -->
    <Teleport to="body">
      <div
        v-if="contextMenu.visible"
        class="fixed z-50 min-w-[180px] rounded-xl bg-base-100 shadow-2xl border border-base-content/10 py-1.5 text-sm overflow-hidden"
        :style="menuStyle"
        @click.stop
      >
        <template v-for="(item, idx) in contextMenu.items" :key="idx">
          <div
            v-if="!item.separator"
            class="flex items-center gap-2.5 px-3 py-1.5 cursor-pointer transition-colors text-sm whitespace-nowrap mx-1 rounded-md"
            :class="isDangerItem(item.label) ? 'hover:bg-error/10 text-error' : 'hover:bg-base-200 text-base-content'"
            @click="item.action"
          >
            <!-- 菜单图标是 SVG 字符串（与 DataGrid 右键菜单一致），必须 v-html 渲染，
                 用 {{ }} 插值会把整段 <svg …> 当文字显示出来 -->
            <span class="flex w-4 flex-shrink-0 items-center justify-center" v-html="item.icon"></span>
            <span class="flex-1">{{ item.label }}</span>
          </div>
          <div v-else class="border-t border-base-content/10 my-1 mx-2"></div>
        </template>
      </div>
    </Teleport>
    <!-- Overlay to close context menu -->
    <div v-if="contextMenu.visible" class="fixed inset-0 z-40 bg-transparent" @click="closeContextMenu"></div>
  </div>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { computed } from 'vue'
import { useConnectionTree } from './composables/useConnectionTree'
import type { DBConnection } from '../../composables/useDBManager'
import RedisFolderNode from './RedisFolderNode.vue'

const props = defineProps<{
  sortedConnections: DBConnection[]
  activeConnectionId: string | null
  selectedTable: string | null
  isConnectionExpanded: (id: string) => boolean
  areTablesExpanded: (id: string) => boolean
  isDatabaseExpanded: (connId: string, dbName: string) => boolean
  areDbTablesExpanded: (connId: string, dbName: string, schema?: string) => boolean
  areDbViewsExpanded: (connId: string, dbName: string, schema?: string) => boolean
  /** schema 节点是否展开（仅 PostgreSQL 使用） */
  isSchemaExpanded?: (connId: string, dbName: string, schema: string) => boolean
  isRedisDatabaseExpanded: (connId: string, dbIndex: number) => boolean
  isRedisFolderExpanded: (connId: string, dbIndex: number, folderPath: string) => boolean
  /**
   * 展开状态的真实 Set（来自 useDBManager 的 expandedState）。
   * 上面那几个 `areXxxExpanded` 是函数，watch 里调用它们**收集不到依赖**——
   * 展开「表/视图」分组时不会触发加载，表现为点了分组一直显示「无表」。
   * 因此需要把 Set 本体传进来供 watch 追踪。
   */
  expandedSets?: {
    connections: Set<string>
    tables: Set<string>
    databases: Set<string>
    schemas: Set<string>
    dbTables: Set<string>
    dbViews: Set<string>
    redisDatabases: Set<string>
    redisFolders: Set<string>
  }
}>()

const emit = defineEmits<{
  select: [id: string]
  'select-table': [connId: string, table: string, dbName?: string]
  'open-table-data': [connId: string, table: string, dbName?: string]
  'open-table-structure': [connId: string, table: string, dbName?: string]
  'open-sql': [connId: string, table?: string, dbName?: string]
  'refresh-tables': [connId: string]
  'delete-table': [connId: string, table: string, dbName?: string]
  toggle: [id: string]
  'toggle-tables': [id: string]
  'toggle-database': [connId: string, dbName: string]
  'toggle-schema': [connId: string, dbName: string, schema: string]
  'toggle-db-tables': [connId: string, dbName: string, schema?: string]
  'toggle-db-views': [connId: string, dbName: string, schema?: string]
  'toggle-redis-database': [connId: string, dbIndex: number]
  'toggle-redis-folder': [connId: string, dbIndex: number, folderPath: string]
  'open-redis-key': [connId: string, dbIndex: number, key: string, keyB64?: string]
  'open-redis-manager': [connId: string, dbIndex: number]
  'open-es-index': [connId: string, index: string]
  'delete-es-index': [connId: string, index: string]
  'add-connection': []
  edit: [conn: any]
  delete: [id: string]
}>()

const ct = useConnectionTree(props, emit)

const {
  searchQuery, contextMenu,
  databases, dbSchemas, loadingSchemas,
  dbTables, dbViews, loadingDatabases, loadingTables, loadingViews, loadingTableComments,
  redisDatabases, redisDbExpansionState, redisDbHasMore, loadingRedisDatabases,
  redisKeyTrees, loadingRedisKeyTrees, tableComments,
  esIndices, loadingEsIndices,
  getFilteredEsIndices, onSelectEsIndex, onEsIndexContext, refreshEsIndices,
  dbTypeIcon, typeIcon, redisDbKey, tableCommentKey,
  closeContextMenu, showContextMenu,
  onSearchFocus, onSelectTable,
  onConnContext, onDatabaseContext, onTableContext, onViewContext,
  onToggleDatabase, onToggleDbTables, onToggleDbViews,
  onToggleSchema, onToggleSchemaTables, onToggleSchemaViews,
  onRedisDatabaseContext, onRedisFolderContext, onRedisKeyContext,
  onToggleRedisDatabase, onToggleRedisFolder, onOpenRedisKey, onFolderContext,
  ensureConnected, getTableTooltip, getTableComment,
  getFilteredDatabases, getFilteredSchemas, getFilteredTables, getFilteredViews, isSchemaNodeExpanded,
  getFilteredRedisDatabases, getRedisRootNodes,
  loadTableComments, loadMoreRedisKeys,
  filterTreeNode, matchesSearch, treeHasMatchingKey,
  countLeaves, fixTreeCounts, mergeKeysIntoTree,
  expandAllForSearch, hasMatchingTables,
  dbKey, refreshTables,
} = ct

defineExpose({ refreshTables, refreshEsIndices })

// Context menu boundary detection — keep menu within viewport
const menuStyle = computed(() => {
  const cm = contextMenu.value
  if (!cm.visible) {return {}}
  const menuWidth = 200
  const menuHeight = Math.min(cm.items.length * 32 + 16, 400)
  const vw = window.innerWidth
  const vh = window.innerHeight
  let x = cm.x
  let y = cm.y
  if (x + menuWidth > vw - 8) {x = Math.max(8, vw - menuWidth - 8)}
  if (y + menuHeight > vh - 8) {y = Math.max(8, vh - menuHeight - 8)}
  return { top: y + 'px', left: x + 'px' }
})

// Detect danger items by label for red highlight
function isDangerItem(label: string): boolean {
  return /删除|清空|DROP|drop/.test(label)
}
</script>

<style scoped>
/* Navicat 树节点密度：统一行高，避免依赖 Tailwind 间距被压缩 */
.tree-row {
  min-height: 22px;
  line-height: 1.35;
}
.tree-row .truncate { line-height: 1.35; }
/* 对象类型分组之间留出间距，避免「表」的长列表与「视图」粘连 */
.tree-group-gap { margin-top: 5px; }

/* Navicat 风格对象搜索框：白底 + 细边框，聚焦时主色描边 */
.tree-search input {
  border-color: color-mix(in oklab, var(--color-base-content) 18%, transparent);
}
.tree-search input:hover {
  border-color: color-mix(in oklab, var(--color-base-content) 28%, transparent);
}
.tree-search input:focus {
  border-color: var(--color-primary);
  box-shadow: 0 0 0 2px color-mix(in oklab, var(--color-primary) 15%, transparent);
}
</style>
