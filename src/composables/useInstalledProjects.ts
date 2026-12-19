/**
 * 搜索结果的安装状态
 * 按实例和资源类型缓存项目与文件名的映射，刷新时以本地文件列表为准。
 */
import { ref, watch } from 'vue';

type Kind = 'mods' | 'resourcepacks' | 'shaderpacks';
type Files = { fileName: string }[];

function records(kind: Kind, instance: string) {
  const key = `installed:${kind}:${instance}`;
  const files = new Map<string, string>();
  try {
    for (const [project, file] of Object.entries(JSON.parse(localStorage.getItem(key) ?? '{}'))) {
      if (typeof file === 'string') files.set(project, file);
    }
  } catch {
    // 缓存不可用不影响安装。
  }
  return {
    files,
    save() {
      try {
        localStorage.setItem(key, JSON.stringify(Object.fromEntries(files)));
      } catch {
        // 仍保留当前对话框的安装状态。
      }
    },
  };
}

// 禁用模组只会改变扩展名，仍应匹配原项目的安装记录。
function baseName(name: string) {
  return name.replace(/\.jar\.disabled$/, '.jar');
}

export function recordProjectUpdate(kind: Kind, instance: string, oldFile: string, newFile: string) {
  if (!newFile || oldFile === newFile) return;
  const cache = records(kind, instance);
  for (const [project, file] of cache.files) {
    if (file === baseName(oldFile)) {
      cache.files.set(project, baseName(newFile));
      cache.save();
    }
  }
}

export function useInstalledProjects(kind: Kind, props: { instanceName: string; localFiles?: Files }) {
  const installed = ref(new Set<string>());
  watch(
    [() => props.instanceName, () => props.localFiles?.map((item) => baseName(item.fileName))],
    ([instance, names]) => {
      const local = new Set(names);
      installed.value = new Set(
        [...records(kind, instance).files].filter(([, file]) => local.has(file)).map(([project]) => project),
      );
    },
    { immediate: true },
  );
  function markInstalled(project: string, file: string) {
    installed.value.add(project);
    if (!file) return;
    const cache = records(kind, props.instanceName);
    cache.files.set(project, baseName(file));
    cache.save();
  }
  return { installed, markInstalled };
}
