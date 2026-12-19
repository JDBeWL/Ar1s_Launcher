/**
 * 实例切换守卫
 * 异步任务开始时取快照，切换到别的实例后旧任务不得再回填状态或继续批量写入。
 */
import { onScopeDispose, watch } from 'vue';

export interface InstanceTask {
  readonly instanceName: string;
  readonly token: number;
}

export function useInstanceScope(getName: () => string) {
  let token = 0;
  onScopeDispose(() => {
    token += 1;
  }, true);

  // 同一轮更新中从 A 切换到 B 再回到 A 时，原任务也必须失效，因此同步递增标识。
  watch(
    getName,
    () => {
      token += 1;
    },
    { flush: 'sync' },
  );

  function begin(): InstanceTask {
    return { instanceName: getName(), token };
  }

  /** 仅判断任务是否仍属于当前实例。异步返回后、回填状态或继续写入前需重新检查。 */
  function isCurrent(task: InstanceTask): boolean {
    return task.token === token && task.instanceName === getName();
  }

  return { begin, isCurrent };
}
