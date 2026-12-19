// @vitest-environment happy-dom
import { expect, it, vi } from 'vitest';
import { mountComponent, settle } from '../../test/mount';
import InstanceSettingsPanel from './InstanceSettingsPanel.vue';
import { useInstanceWrites } from '../../stores/instanceWrites';
const mocks = vi.hoisted(() => ({ save: vi.fn(), version: vi.fn() }));
vi.mock('../../services', () => ({
  instanceApi: {
    getInstanceSettings: async () => ({
      target: 'sky-dir',
      javaPath: null,
      memoryMb: 4096,
      windowHeight: null,
      windowWidth: null,
      jvmExtraArgs: null,
    }),
    setInstanceSettings: mocks.save,
  },
  configApi: { getConfig: async () => ({ auto_match_java: true }), checkMemoryWarning: async () => '' },
  javaApi: {
    previewAutoJava: async () => ['jdk21', 21],
    findJavaInstallations: async () => ['jdk17'],
    getCustomJavaPaths: async () => [],
    getJavaVersion: mocks.version,
  },
}));
vi.mock('../../stores/settings', () => ({
  useSettingsStore: () => ({ totalMemoryMB: 16384, loadSystemMemory: async () => {} }),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }));
it('探测期间修改内存也会保存，后续编辑保留启动弹窗固定的 Java', async () => {
  const probe = Promise.withResolvers<string>();
  mocks.version.mockReturnValue(probe.promise);
  const panel = mountComponent(InstanceSettingsPanel, { props: { instanceName: 'Sky' } });
  try {
    await settle();
    expect(panel.get('.launch-preview').text()).toContain('Java 21');
    const writes = useInstanceWrites();
    expect(mocks.version).toHaveBeenCalled();
    const choose = (label: string) =>
      panel
        .findAll('.v-chip')
        .find((node) => node.text() === label)!
        .trigger('click');
    await choose('6 GB');
    await writes.flush('Sky');
    expect(mocks.save).toHaveBeenCalledWith('Sky', expect.objectContaining({ memoryMb: 6144 }));
    probe.resolve('17');
    await settle();
    expect(await writes.pinJava('Sky', 'jdk17', 'game')).toBe(true);
    await choose('8 GB');
    await writes.flush('Sky');
    expect(panel.get('.launch-preview').text()).toContain('8192 MB');
    expect(panel.get('.launch-preview').text()).not.toContain('Java 21');
    expect(mocks.save).toHaveBeenLastCalledWith('Sky', expect.objectContaining({ memoryMb: 8192, javaPath: 'jdk17' }));
    mocks.save.mockRejectedValueOnce(new Error('disk full'));
    await choose('6 GB');
    expect(await writes.flush('Sky')).toBe(false);
    await settle();
    expect(panel.get('.launch-preview').text()).toContain('8192 MB');
  } finally {
    panel.unmount();
  }
});
