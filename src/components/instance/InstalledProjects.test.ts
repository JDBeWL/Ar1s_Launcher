// @vitest-environment happy-dom
import { expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../../test/mount';
import { recordProjectUpdate } from '../../composables/useInstalledProjects';
import ModBrowserDialog from './ModBrowserDialog.vue';
import ShaderPackBrowserDialog from './ShaderPackBrowserDialog.vue';
import ResourcePackBrowserDialog from './ResourcePackBrowserDialog.vue';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

it.each([
  ['mods', ModBrowserDialog, 'a.jar', 'b.jar.disabled'],
  ['resourcepacks', ResourcePackBrowserDialog, 'a.zip', 'b.zip'],
  ['shaderpacks', ShaderPackBrowserDialog, 'a.zip', 'b.zip'],
] as const)('%s 重开搜索和更新文件后保持安装状态，删除后可重装', async (kind, dialog, fileName, updated) => {
  localStorage.clear();
  const file = { fileName, name: 'Example', versionNumber: '1' };
  invoke.mockImplementation(async (cmd: string) =>
    cmd.startsWith('search_')
      ? { hits: [{ slug: 'example', title: 'Example', downloads: 100 }], total_hits: 1 }
      : { ...file, installed: [file] },
  );
  const mount = (name?: string) =>
    mountComponent(dialog, {
      props: { instanceName: 'Sky', modelValue: false, localFiles: name ? [{ fileName: name }] : [] },
      global: { stubs: { VDialog: { template: '<div><slot /></div>' } } },
    });
  let page = mount();
  const button = () => page.get('.v-list-item button');
  const open = async () => {
    await page.setProps({ modelValue: true });
    await settle();
  };
  try {
    await open();
    await button().trigger('click');
    await settle();
    expect(button().text()).toBe('已安装');
    await page.setProps({ modelValue: false, localFiles: [{ fileName }] });
    await open();
    expect(button().attributes('disabled')).toBeDefined();
    page.unmount();
    recordProjectUpdate(kind, 'Sky', fileName, updated);
    page = mount(updated);
    await open();
    expect(button().text()).toBe('已安装');
    await page.setProps({ localFiles: [] });
    expect(button().text()).toBe('安装');
    expect(button().attributes('disabled')).toBeUndefined();
  } finally {
    page.unmount();
  }
});
