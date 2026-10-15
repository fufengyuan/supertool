export interface Todo {
  id: string;
  text: string;
  completed: boolean;
  completedAt: string | null;
  createdAt: string;
  updatedAt: string;
  priority: 'high' | 'medium' | 'low' | '';
  tag: string;
  projectId?: string;
  dueDate?: string;
  description?: string;
  repeatType?: string;
  repeatInterval?: number;
  orderNum?: number;
  editedBy?: string;
  assignedTo?: string;
  owner?: string;
  comments?: Comment[];
}

export interface Comment {
  id: string;
  author: string;
  content: string;
  timestamp: string;
}

export interface Subtask {
  id: string;
  todoId: string;
  text: string;
  completed: boolean;
  orderNum: number;
  createdAt?: string;
  updatedAt?: string;
}

export interface Tag {
  name: string;
}

export interface Project {
  id: string;
  name: string;
  description?: string;
  color?: string;
  category?: string;
  archived?: boolean;
  gitUrl1?: string;
  gitUrl2?: string;
  repoPath?: string;
  branch?: string;
  repoPath2?: string;
  branch2?: string;
  /** 关联的 Git 仓库 ID（后端字段，types 曾缺失导致保存时被覆盖清空） */
  gitRepoId?: string;
  gitRepoId2?: string;
  createdAt: string;
  updatedAt: string;
  stats?: {
    total: number;
    completed: number;
    progress: number;
  };
}

export type SortBy = 'priority' | 'dueDate' | 'createdAt' | 'default' | null;

export type Priority = 'high' | 'medium' | 'low' | '';

export type ViewMode =
  | 'todo'
  | 'weekly-report'
  | 'projects'
  | 'servers'
  | 'data-backup'
  | 'notifications'
  | 'database'
  | 'mfa'
  | 'notes'
  | 'cicd'
  | 'devtools'
  | 'accounting'
  | 'vpn'
  | 'log-aggregator'
  | 'git';

// Git Repository types
export interface GitRepo {
  id: string
  name: string
  path: string
  remote?: string
  branch?: string
  lastOpened?: string
  createdAt: string
  updatedAt: string
}

export type FilterMode = 'all' | 'active' | 'completed';

export type ToastType = 'success' | 'error' | 'warning' | 'info';

export interface ToastItem {
  id: number;
  message: string;
  type: ToastType;
  duration: number;
  progress: number;
  _timer?: ReturnType<typeof setInterval>;
}

export interface LogEntry {
  timestamp: string;
  level: number;
  levelLabel: string;
  message: string;
  context: string;
}

export interface TodoFilterOptions {
  filter?: FilterMode;
  tagFilter?: string;
  searchQuery?: string;
  priorityFilter?: string;
  statusFilter?: FilterMode;
  sortBy?: SortBy;
}

export interface DeployPreflightResult {
  name: string;
  passed: boolean;
  message: string;
}

export interface DeployPreflightReport {
  passed: boolean;
  results: DeployPreflightResult[];
}

export interface UserInfo {
  name: string;
}

export interface ExportOptions {
  scope?: string;
}

export interface ImportOptions {
  mode?: 'merge' | 'replace';
}

export interface PerformanceMetrics {
  componentRenders: Map<string, { count: number; total: number; max: number }>;
  operationTimings: Array<{ name: string; duration: number; timestamp: number }>;
  fps: number;
  memoryUsage: {
    usedJSHeapSize: number;
    totalJSHeapSize: number;
    jsHeapSizeLimit: number;
  } | null;
  virtualListEnabled: boolean;
}

export interface ErrorHandlerOptions {
  context?: string;
  showToast?: boolean;
  rethrow?: boolean;
}

export type ErrorCategory =
  | 'network'
  /**
   * **目标远程主机**不可达或拒绝连接 —— 与 `network`（用户自己的网络）区分开。
   *
   * 为什么必须分开（2026-10-15 浏览器实测）：SSH/SFTP/日志搜索失败时后端返回
   * `TCP 连接失败: Connection refused (os error 61)`，其中的 `connection`
   * 命中了 `network` 的判据 → 文案变成「网络连接失败，**请检查网络设置**后重试」。
   * 而真实原因是**目标服务器**没开 SSH / 端口不通 / VPN 没连上，
   * 用户去查自己的网络只会白费功夫。
   *
   * 影响面很广：所有经 SSH 的功能（服务器监控/终端/SFTP/日志/Nginx/CI-CD）同此。
   */
  | 'remote'
  | 'database'
  | 'validation'
  /**
   * 该能力在当前运行环境（浏览器版 Web）不可用 —— 例如只有桌面客户端
   * 才有的本机 AI 模型、系统托盘、原生菜单。
   *
   * 单独分类的意义：这类错误的**原文**是内部命令名
   * （`Web 端暂未实现命令: notification_test`），
   * 直接显示给用户既泄露实现细节、又完全没指导性；
   * 归到 `unknown` 会让 `getUserMessage` 原样透出它。
   */
  | 'unsupported'
  | 'unknown';

export interface MfaSecret {
  id: string;
  name: string;
  secret: string;
  digits: number;
  period: number;
  algorithm: string;
  account?: string;
  issuer?: string;
  createdAt: string;
  updatedAt: string;
}

export interface AccountingCategory {
  id: string;
  name: string;
  type: 'income' | 'expense';
  icon: string;
  color?: string;
  sortOrder: number;
  createdAt: string;
  updatedAt?: string;
}

export interface AccountingRecord {
  id: string;
  date: string;
  type: 'income' | 'expense';
  category: string;
  amount: number;
  description: string;
  status: string;
  attachmentPath: string | null;
  // Enterprise fields
  voucherNumber?: string;
  receiptType?: string;
  receiptPath?: string;
  entity?: string;
  project?: string;
  supplier?: string;
  invoiceNumber?: string;
  taxAmount?: number;
  paymentMethod?: string;
  approver?: string;
  attachmentsJson?: string;
  createdBy: string;
  createdAt: string;
  updatedAt: string;
}

// ============ WireGuard ============

export interface WireGuardConfig {
  id: string;
  name: string;
  privateKey: string;
  publicKey: string;
  address: string;
  dns?: string;
  mtu?: number;
  peerPublicKey: string;
  peerEndpoint: string;
  peerAllowedIPs: string;
  peerPersistentKeepalive?: number;
  presharedKey?: string;
  createdAt: string;
  updatedAt: string;
}

export interface WireGuardStatus {
  connected: boolean;
  configId: string | null;
  configName: string | null;
  state: string;
  log: string[];
  connectedSince?: string;
  bytesSent: number;
  bytesReceived: number;
  latestHandshake?: string;
}

// ============ Log Aggregator ============

export interface LogPreset {
  id: string;
  name: string;
  serverIds: string[];
  logPath: string;
  path?: string;
  description?: string;
  logType: 'file' | 'journalctl' | 'docker' | 'custom';
  keywords: string[];
  maxLines: number;
  createdAt: string;
  updatedAt: string;
}

export interface LogStreamParams {
  serverIds: string[];
  command: string;
  maxLines?: number;
}

export interface LogLine {
  serverId: string;
  serverName: string;
  timestamp: number;
  content: string;
  level: 'info' | 'warn' | 'error' | 'debug';
  raw: string;
  html?: string;
  sortKey?: number;
}


// ============ Additional types for Tauri ============

export interface DbConnectionConfig {
  id?: string;
  name: string;
  type: 'mysql' | 'postgresql' | 'redis' | 'sqlite';
  host?: string;
  port?: number;
  username?: string;
  password?: string;
  database?: string;
  path?: string;
  dbIndex?: number;
  requiresApproval?: boolean;
}

export interface Server {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  password?: string;
  sshKeyPath?: string;
  /**
   * 认证方式：密码与 SSH 密钥二选一。
   * 仅用于提交给后端做互斥校验，**不入库**；读取时由 sshKeyPath 是否有值推导。
   */
  authType?: 'password' | 'key';
  privateKey?: string;
  protocol?: string;
  tags?: string[];
  description?: string;
  groupId?: string | null;
  requiresApproval?: boolean;
  orderNum?: number;
  createdAt?: string;
  updatedAt?: string;
}

export interface ServerGroup {
  id: string;
  name: string;
  color?: string;
  description?: string;
  parentId?: string | null;
  orderNum?: number;
  createdAt?: string;
  updatedAt?: string;
}

export interface ApiResponse<T = any> {
  success: boolean;
  data?: T;
  error?: string;
}

export interface ProjectStats {
  total: number;
  completed: number;
  progress: number;
}

export interface NotificationSettings {
  enabled: boolean;
  reminderTime: number;
  soundEnabled: boolean;
  desktopEnabled: boolean;
  quietHoursEnabled?: boolean;
  quietHoursStart?: string;
  quietHoursEnd?: string;
  dailySummaryEnabled?: boolean;
  dailySummaryTime?: string;
  muteCompleted?: boolean;
}

export interface Note {
  id: string;
  title: string;
  content: string;
  /** null = 未分组；undefined = 未提供（PATCH 语义） */
  groupId?: string | null;
  pinned?: boolean;
  createdAt: string;
  updatedAt: string;
  orderNum?: number;
}

export interface NoteGroup {
  id: string;
  name: string;
  icon?: string;
  color?: string;
  orderNum?: number;
  createdAt: string;
  updatedAt?: string;
}

export interface WeeklyReport {
  id: string;
  title: string;
  content: string;
  weekStart: string;
  weekEnd: string;
  createdAt: string;
  updatedAt: string;
}

export interface Budget {
  id: string;
  category: string;
  amount: number;
  period: 'monthly' | 'yearly';
  createdAt: string;
  updatedAt: string;
}

