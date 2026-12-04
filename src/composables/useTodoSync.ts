import { getTauriAPI } from '../utils/tauri-api'
import { ref } from 'vue';
import type { Ref } from 'vue';
import { useErrorHandler } from './useErrorHandler';
import type { Todo, ExportOptions, ImportOptions } from '../types';

/**
 * useTodoSync - 数据同步/导入导出 composable
 * 封装 export/import 和协作广播相关调用
 */
export function useTodoSync() {
  const { handleError } = useErrorHandler();
  const syncing: Ref<boolean> = ref(false);

  // ============ 协作广播 ============

  const broadcastTaskUpdate = async (todo: Todo): Promise<void> => {
    try {
      const plainTodo = JSON.parse(JSON.stringify(todo))
      await getTauriAPI().broadcastTaskUpdate(plainTodo);
    } catch (err) {
      handleError(err, { context: 'broadcastTaskUpdate', showToast: false });
    }
  };

  const broadcastTaskComment = async (todoId: string, comment: unknown): Promise<void> => {
    try {
      const plainComment = JSON.parse(JSON.stringify(comment))
      await getTauriAPI().broadcastTaskComment(todoId, plainComment);
    } catch (err) {
      handleError(err, { context: 'broadcastTaskComment', showToast: false });
    }
  };

  // ============ 用户信息 ============

  // 用户信息改从 lanchat 的 profile 取（原 lan_get_user_info 已随旧 LAN 删除）。
  // 注意：不要在这里调用不存在的命令 —— Tauri 对未注册命令会 **panic**，
  // 表现为"点一下就闪退"（2026-12-04 实测）。
  const getUserInfo = async (): Promise<{ name: string }> => {
    try {
      // 走统一 IPC 通道（项目守则：禁止 composable 直接 import invoke）
      const profile = await getTauriAPI().lcGetProfile();
      return { name: profile?.nickname || '我' };
    } catch (err) {
      handleError(err, { context: 'getUserInfo', showToast: false });
      return { name: '我' };
    }
  };

  // ============ 导入/导出 ============

  const exportData = async (options: ExportOptions): Promise<unknown> => {
    syncing.value = true;
    try {
      return await getTauriAPI().exportData(options);
    } catch (err) {
      handleError(err, { context: 'exportData' });
      throw err;
    } finally {
      syncing.value = false;
    }
  };

  const importJson = async (options: ImportOptions): Promise<unknown> => {
    syncing.value = true;
    try {
      return await getTauriAPI().importJson(options);
    } catch (err) {
      handleError(err, { context: 'importJson' });
      throw err;
    } finally {
      syncing.value = false;
    }
  };

  const exportCsv = async (options: ExportOptions): Promise<unknown> => {
    syncing.value = true;
    try {
      return await getTauriAPI().exportCsv(options);
    } catch (err) {
      handleError(err, { context: 'exportCsv' });
      throw err;
    } finally {
      syncing.value = false;
    }
  };

  const exportWordReport = async (reportData: unknown): Promise<unknown> => {
    try {
      return await getTauriAPI().exportWordReport(reportData);
    } catch (err) {
      handleError(err, { context: 'exportWordReport' });
      throw err;
    }
  };

  return {
    syncing,
    // 协作广播
    broadcastTaskUpdate,
    broadcastTaskComment,
    // 用户信息
    getUserInfo,
    // 导入导出
    exportData,
    importJson,
    exportCsv,
    exportWordReport,
  };
}
