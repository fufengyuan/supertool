import { getTauriAPI } from '../utils/tauri-api'
import { ref } from 'vue';
import type { Ref } from 'vue';
import { useErrorHandler } from './useErrorHandler';
import type { Todo, Comment } from '../types';
import { confirmDialog } from '@/utils/confirmDialog'

interface TodosApi {
  getUserInfo: () => Promise<{ name: string }>;
  broadcastTaskComment: (todoId: string, comment: Comment) => Promise<void>;
}

interface TodoStore {
  todos: Ref<Todo[]>;
}

/**
 * useTodoCollaboration - 抽取协作、LAN 事件监听逻辑
 * 管理协作编辑状态、评论、局域网广播
 */
export function useTodoCollaboration(todosApi: TodosApi) {
  const { handleError } = useErrorHandler();
  const collaboratingUsers: Ref<Record<string, string>> = ref<any>({});
  const taskComments: Ref<Record<string, Comment[]>> = ref<any>({});
  const commentInputs: Ref<Record<string, string>> = ref<any>({});

  const addComment = async (todoId: string): Promise<void> => {
    const content = commentInputs.value[todoId];
    if (!content || !content.trim()) {return;}

    try {
      const userInfo = await todosApi.getUserInfo();

      const newComment: Comment = {
        id: crypto.randomUUID(),
        author: userInfo.name,
        content: content.trim(),
        timestamp: new Date().toISOString(),
      };

      if (!taskComments.value[todoId]) {
        taskComments.value[todoId] = [];
      }
      taskComments.value[todoId].push(newComment);

      commentInputs.value[todoId] = '';

      await todosApi.broadcastTaskComment(todoId, newComment);
    } catch (error) {
      handleError(error, { context: 'addComment' });
    }
  };

  // 本地协作状态：只在本进程内标记"谁正在编辑"，不再跨机广播。
  // 跨机协作提示依赖旧 LAN 的广播能力，已随 core/lan.rs 一并移除（2026-12-04）。
  const startCollaborationEdit = async (todo: Todo): Promise<void> => {
    try {
      const userInfo = await todosApi.getUserInfo();
      collaboratingUsers.value[todo.id] = userInfo.name;
    } catch (error) {
      handleError(error, { context: 'startCollaborationEdit' });
    }
  };

  const endCollaborationEdit = async (todoId: string): Promise<void> => {
    delete collaboratingUsers.value[todoId];
  };

  const handleMarkdownDoubleClick = async (todo: Todo, onEdit: (todo: Todo) => void): Promise<void> => {
    const currentUser = await todosApi.getUserInfo();
    if (collaboratingUsers.value[todo.id] && collaboratingUsers.value[todo.id] !== currentUser.name) {
      if (await confirmDialog(`${collaboratingUsers.value[todo.id]} 正在编辑此任务，是否要覆盖其编辑？`, { title: '确认覆盖', kind: 'warning' })) {
        await startCollaborationEdit(todo);
        onEdit(todo);
      }
    } else {
      await startCollaborationEdit(todo);
      onEdit(todo);
    }
  };

  const setupLanListeners = (todoStore: TodoStore): void => {
    getTauriAPI().onTaskUpdated((data) => {
      const todoIndex = todoStore.todos.value.findIndex(t => t.id === data.todo.id);
      if (todoIndex !== -1) {
        todoStore.todos.value[todoIndex] = { ...data.todo };
      }
    });

    getTauriAPI().onTaskStatusChanged((data) => {
      const todoIndex = todoStore.todos.value.findIndex(t => t.id === data.todo.id);
      if (todoIndex !== -1) {
        todoStore.todos.value[todoIndex] = { ...data.todo };
      }
    });

    getTauriAPI().onTaskCommentAdded((data) => {
      if (!taskComments.value[data.todoId]) {
        taskComments.value[data.todoId] = [];
      }
      taskComments.value[data.todoId].push(data.comment as Comment);
    });

    // 协作编辑提示已移除（2026-12-04）：旧 LAN 的 lan_broadcast_collaboration
    // 随 core/lan.rs 一起删除，发送端不存在，接收端保留只会永远收不到事件。
  };

  return {
    collaboratingUsers,
    taskComments,
    commentInputs,
    addComment,
    startCollaborationEdit,
    endCollaborationEdit,
    handleMarkdownDoubleClick,
    setupLanListeners,
  };
}
