/**
 * Tauri 请求与缓存管理
 * 为各业务接口提供并发请求合并、游戏目录缓存失效和长任务调用策略。
 */
import { CacheKeys, cache } from '../cache';
import { NO_TIMEOUT, invokeCommand, type InvokeCommandOptions } from '../invoke';

const pendingRequests = new Map<string, Promise<unknown>>();

function invalidateGameDirInfo(): void {
  cache.deleteByPrefix(`${CacheKeys.CONFIG}:game_dir_info`);
}

/** 操作前清除旧快照，结束时再次清除执行期间读入的中间状态，包括操作失败的情况。 */
export async function withGameDirInfoInvalidation<T>(operation: () => Promise<T>): Promise<T> {
  invalidateGameDirInfo();
  try {
    return await operation();
  } finally {
    invalidateGameDirInfo();
  }
}

/**
 * 仅合并命令名与参数 JSON 相同的在途请求。超时选项不参与匹配，以首个调用为准。
 * 请求结束后立即移除记录，带有独立副作用的写操作应直接调用 `invokeCommand`。
 */
export async function dedupedInvoke<T>(
  cmd: string,
  args?: Record<string, unknown>,
  options?: InvokeCommandOptions,
): Promise<T> {
  const key = `${cmd}:${JSON.stringify(args ?? {})}`;
  const pending = pendingRequests.get(key) as Promise<T> | undefined;
  if (pending) return pending;

  const promise = invokeCommand<T>(cmd, args, options).finally(() => {
    pendingRequests.delete(key);
  });

  pendingRequests.set(key, promise);
  return promise;
}

/** 等待长任务自行结束，取消由对应的后端命令处理。 */
export function invokeLong<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return invokeCommand<T>(cmd, args, NO_TIMEOUT);
}

/** 合并多个面板同时发起的长时间查询，例如扫描存档目录。 */
export function dedupedInvokeLong<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return dedupedInvoke<T>(cmd, args, NO_TIMEOUT);
}
