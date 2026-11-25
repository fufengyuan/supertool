/**
 * CICD 配置分组的树形结构工具。
 *
 * 数据模型刻意保持兼容：`cicd_configs.groupName` 仍是字符串，用 `/` 表示层级
 * （如 `示例项目/测试环境/后端`）。这样：
 * - 不需要改表结构 / CLI / Web 分发 / 备份清单；
 * - 历史平铺分组（不含 `/`）自动成为一级节点，行为不变；
 * - 中间层级由子路径派生，不需要单独存「空父分组」。
 *
 * 所有函数都是纯函数，便于单测；UI 只负责把 flatten 结果渲染出来。
 */

/** 内置分组名（不参与重命名/删除，作为兜底归属） */
export const UNGROUPED = '未分组';

/**
 * 规范化分组路径：去掉空白段、首尾 `/`、重复 `/`。
 * 空路径回落到「未分组」，保证任何配置都有可渲染的归属节点。
 */
export function normalizeGroupPath(raw: string | null | undefined): string {
  const segments = String(raw ?? '')
    .split('/')
    .map(segment => segment.trim())
    .filter(Boolean);
  return segments.length ? segments.join('/') : UNGROUPED;
}

export interface GroupTreeNode<T> {
  /** 完整路径，如 `示例项目/测试环境` */
  path: string;
  /** 当前层级名称（最后一段） */
  name: string;
  /** 0 起算的层级深度 */
  depth: number;
  /** 直接挂在该分组的配置 */
  configs: T[];
  /** 子分组（保持插入顺序） */
  children: GroupTreeNode<T>[];
  /** 整个子树（含自身）的配置总数 */
  count: number;
  hasChildren: boolean;
}

/**
 * 由 `Map<分组完整路径, 配置[]>` 构建森林。
 *
 * Map 的插入顺序被保留（后端返回顺序 / 搜索顺序），只在缺失中间层级时补节点。
 * 同一路径的不同写法（`A/B` 与 ` A / B `）会归并到同一个节点。
 */
export function buildGroupTree<T>(grouped: Map<string, T[]>): GroupTreeNode<T>[] {
  const roots: GroupTreeNode<T>[] = [];
  const index = new Map<string, GroupTreeNode<T>>();

  function ensure(path: string): GroupTreeNode<T> {
    const existing = index.get(path);
    if (existing) {
      return existing;
    }
    const segments = path.split('/');
    const node: GroupTreeNode<T> = {
      path,
      name: segments[segments.length - 1],
      depth: segments.length - 1,
      configs: [],
      children: [],
      count: 0,
      hasChildren: false,
    };
    index.set(path, node);
    if (segments.length === 1) {
      roots.push(node);
    } else {
      const parent = ensure(segments.slice(0, -1).join('/'));
      parent.children.push(node);
      parent.hasChildren = true;
    }
    return node;
  }

  for (const [rawPath, configs] of grouped) {
    ensure(normalizeGroupPath(rawPath)).configs.push(...configs);
  }

  function countSubtree(node: GroupTreeNode<T>): number {
    node.count =
      node.configs.length +
      node.children.reduce((sum, child) => sum + countSubtree(child), 0);
    return node.count;
  }
  roots.forEach(countSubtree);

  return roots;
}

export type GroupTreeRow<T> =
  | {
      kind: 'group';
      key: string;
      path: string;
      name: string;
      depth: number;
      count: number;
      hasChildren: boolean;
      expanded: boolean;
    }
  | { kind: 'empty'; key: string; path: string; depth: number }
  | { kind: 'config'; key: string; config: T; depth: number };

/**
 * 把森林按 `expanded` 展开成可直接 `v-for` 的扁平行。
 *
 * 顺序：先子分组、后挂在本节点的配置（文件夹在前、叶子在后）。
 * 空节点在展开时产出一行 `empty`，供 UI 显示「暂无配置」。
 */
export function flattenGroupTree<T>(
  roots: GroupTreeNode<T>[],
  expanded: ReadonlySet<string>,
  keyOf: (config: T) => string,
): GroupTreeRow<T>[] {
  const rows: GroupTreeRow<T>[] = [];

  function walk(node: GroupTreeNode<T>): void {
    const open = expanded.has(node.path);
    rows.push({
      kind: 'group',
      key: `g:${node.path}`,
      path: node.path,
      name: node.name,
      depth: node.depth,
      count: node.count,
      hasChildren: node.hasChildren,
      expanded: open,
    });
    if (!open) {
      return;
    }
    for (const child of node.children) {
      walk(child);
    }
    for (const config of node.configs) {
      rows.push({
        kind: 'config',
        key: `c:${node.path}:${keyOf(config)}`,
        config,
        depth: node.depth + 1,
      });
    }
    if (!node.hasChildren && node.configs.length === 0) {
      rows.push({ kind: 'empty', key: `e:${node.path}`, path: node.path, depth: node.depth + 1 });
    }
  }

  roots.forEach(walk);
  return rows;
}

/** 收集森林里所有节点路径（用于初始化展开态） */
export function collectGroupPaths<T>(roots: GroupTreeNode<T>[]): string[] {
  const paths: string[] = [];
  function walk(node: GroupTreeNode<T>): void {
    paths.push(node.path);
    node.children.forEach(walk);
  }
  roots.forEach(walk);
  return paths;
}

/** 路径自身及其所有祖先，如 `A/B/C` → `['A', 'A/B', 'A/B/C']` */
export function groupPathWithAncestors(path: string): string[] {
  const segments = normalizeGroupPath(path).split('/');
  return segments.map((_, i) => segments.slice(0, i + 1).join('/'));
}

/**
 * 判断分组是否落在某节点子树内（含节点自身）。
 * 必须按 `/` 段边界匹配，避免 `A` 误伤 `AB`。
 */
export function isInGroupSubtree(groupName: string, path: string): boolean {
  const group = normalizeGroupPath(groupName);
  const root = normalizeGroupPath(path);
  return group === root || group.startsWith(`${root}/`);
}

/** 重命名/移动分组：把前缀替换为新路径，段边界严格匹配 */
export function replaceGroupPrefix(groupName: string, oldPath: string, newPath: string): string {
  const group = normalizeGroupPath(groupName);
  const from = normalizeGroupPath(oldPath);
  const to = normalizeGroupPath(newPath);
  if (group === from) {
    return to;
  }
  if (group.startsWith(`${from}/`)) {
    return `${to}${group.slice(from.length)}`;
  }
  return group;
}

/** 去重并保持首次出现顺序（重命名后父子路径可能撞车） */
export function dedupeGroupPaths(paths: string[]): string[] {
  return [...new Set(paths.map(normalizeGroupPath))];
}