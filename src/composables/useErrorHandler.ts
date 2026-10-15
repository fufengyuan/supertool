/**
 * useErrorHandler.ts — 全局错误处理 composable
 *
 * - handleError(error, context) — 统一错误处理
 * - showErrorToast(error) — 显示错误 Toast
 * - logError(error, context) — 记录错误日志
 * - 错误分类: network / database / validation / unknown
 */
import { useToast } from './useToast';
import { error as logErrorEntry } from '../services/logger';
import type { ErrorCategory, ErrorHandlerOptions } from '../types';

/**
 * 根据错误消息或错误对象分类错误类型
 */
function classifyError(err: unknown): ErrorCategory {
  const msg = (typeof err === 'string' ? err : (err as Error)?.message ?? '').toLowerCase();

  // ★ 目标主机不可达类：**必须排在 network 之前**。
  //
  //   否则后端 SSH/SFTP 的 `TCP 连接失败: Connection refused` 会命中下面
  //   network 判据里的 `connection` → 归为 network →
  //   文案「请检查网络设置」，把用户引向**自己的**网络（错的方向）。
  //   2026-10-15 浏览器实测（Nginx 预检测试）：实际是目标机没开 SSH。
  //   影响面：所有经 SSH 的功能（监控/终端/SFTP/日志/Nginx/CI-CD）。
  if (
    msg.includes('连接失败') ||
    msg.includes('连接超时') ||
    msg.includes('econnrefused') ||
    msg.includes('ehostunreach') ||
    msg.includes('enetunreach') ||
    msg.includes('connection refused') ||
    msg.includes('connection timed out') ||
    msg.includes('ssh: connect') ||
    msg.includes('no route to host')
  ) {
    return 'remote';
  }

  if (
    msg.includes('network') ||
    msg.includes('fetch') ||
    msg.includes('connection') ||
    msg.includes('timeout') ||
    msg.includes('enotfound') ||
    msg.includes('econnrefused') ||
    msg.includes('err_internet_disconnected')
  ) {
    return 'network';
  }

  if (
    msg.includes('database') ||
    msg.includes('sqlite') ||
    msg.includes('sql') ||
    msg.includes('disk') ||
    msg.includes('read-only') ||
    msg.includes('ENOSPC')
  ) {
    return 'database';
  }

  // ★ 环境不支持类：**必须排在 validation / unknown 之前**，
  //   否则内部命令名会被原样透出（本会话修过助手面板与图像处理页的同类问题，
  //   那两处是各自兜底；这里是全站统一入口 —— 一处修、171 个调用点受益）。
  if (
    msg.includes('暂未实现') ||
    msg.includes('未实现命令') ||
    msg.includes('not implemented') ||
    msg.includes('unsupported') ||
    msg.includes('not supported')
  ) {
    return 'unsupported';
  }

  if (
    msg.includes('validation') ||
    msg.includes('invalid') ||
    msg.includes('required') ||
    msg.includes('must be') ||
    msg.includes('should be') ||
    msg.includes('格式') ||
    msg.includes('不能为空') ||
    msg.includes('无效')
  ) {
    return 'validation';
  }

  return 'unknown';
}

/**
 * 获取错误的用户友好消息
 */
function getUserMessage(err: unknown, category: ErrorCategory): string {
  switch (category) {
    case 'network':
      return '网络连接失败，请检查网络设置后重试';
    case 'remote':
      // 与 network 区分：失败发生在**目标主机**侧，
      // 让用户去改本机网络设置是错误的方向。
      return '无法连接目标服务器，请确认该主机可达、SSH 端口开放（或在 VPN 内）后重试';
    case 'database':
      return '数据库操作失败，请检查磁盘空间或重启应用';
    case 'unsupported':
      // 不回显原文（含内部命令名），改为可行动的说明。
      // 具体哪个功能不支持由调用方的 `context` 补充
      // （`getToastMessage` 会拼成 `[测试通知] 该功能需要在桌面客户端中使用…`）。
      return '该功能需要在桌面客户端中使用（当前为浏览器版，未提供此能力）';
    case 'validation':
      return typeof err === 'string' ? err : (err as Error)?.message || '输入数据格式不正确';
    default:
      return typeof err === 'string' ? err : (err as Error)?.message || '发生未知错误';
  }
}

/**
 * 获取错误提示 Toast 消息
 */
function getToastMessage(err: unknown, category: ErrorCategory, context: string): string {
  const userMsg = getUserMessage(err, category);
  if (!context) {return userMsg;}
  // ⚠️ `context` 是**内部函数名**（`testNginxConfigContent`、`broadcastTaskUpdate` …），
  //   只在少数情况下才该让用户看到。
  //
  // 2026-10-15 浏览器实测：Nginx「预检测试」在目标机不可达时弹出
  //   `[testNginxConfigContent] 网络连接失败，请检查网络设置后重试`
  // —— 内部函数名泄露；且归因误导（实际是 **SSH 连不上目标机**，
  // 却提示用户去检查自己的网络设置）。
  //
  // 但也不能一刀切删掉：`unsupported` 的中文文案是通用的
  // （"该功能需要在桌面客户端中使用"），**不拼 context 用户不知道是哪个功能**
  // —— 原注释已写明这个用途。故按分类区分：
  //   · unsupported → 保留（消歧必要，且文案本身不含内部名）
  //   · 其它 → 不拼内部函数名（网络/数据库/校验/原文文案已足够具体）
  if (category === 'unsupported') {
    return `[${context}] ${userMsg}`;
  }
  return userMsg;
}

/**
 * 统一错误处理 composable
 */
export function useErrorHandler() {
  const toast = useToast();

  /**
   * 记录错误日志
   */
  function logError(error: unknown, context: string = ''): ErrorCategory {
    const category = classifyError(error);
    const msg = typeof error === 'string' ? error : (error as Error)?.message ?? String(error);
    logErrorEntry(`[${category}] ${msg}`, context);
    return category;
  }

  /**
   * 显示错误 Toast
   */
  function showErrorToast(error: unknown, context: string = ''): void {
    const category = classifyError(error);
    const message = getToastMessage(error, category, context);
    toast.error(message, 5000);
  }

  /**
   * 统一错误处理 — 同时记录日志和显示 Toast
   */
  function handleError(
    error: unknown,
    { context = '', showToast = true, rethrow = false }: ErrorHandlerOptions = {}
  ): { category: ErrorCategory; userMessage: string } {
    const category = logError(error, context);

    if (showToast) {
      showErrorToast(error, context);
    }

    if (rethrow) {
      throw error;
    }

    return {
      category,
      userMessage: getUserMessage(error, category),
    };
  }

  return {
    handleError,
    showErrorToast,
    logError,
    classifyError,
  };
}

export { classifyError, getUserMessage };
