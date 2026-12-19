/**
 * 游戏进程状态
 * 同一实例可以启动多次，按 PID 记录进程，退出时只移除对应记录。
 */
import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
export interface GameProcess {
  pid: number;
  instance: string;
  state: 'waiting' | 'running' | 'stopped';
}
export const useGameProcesses = defineStore('gameProcesses', () => {
  const processes = ref(new Map<number, GameProcess>());
  function update(event: GameProcess) {
    if (event.state === 'stopped') processes.value.delete(event.pid);
    else processes.value.set(event.pid, event);
  }
  function has(name: string) {
    return [...processes.value.values()].some((p) => p.instance === name);
  }
  function isWaiting(name: string) {
    return [...processes.value.values()].some((p) => p.instance === name && p.state === 'waiting');
  }
  const waiting = computed(() => [...processes.value.values()].find((p) => p.state === 'waiting')?.instance);
  return { processes, waiting, isWaiting, has, update };
});
