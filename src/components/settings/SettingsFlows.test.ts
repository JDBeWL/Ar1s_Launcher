// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from 'vitest';
import { createPinia } from 'pinia';
import { mountComponent, settle } from '../../test/mount';
import { useAuthStore } from '../../stores/authStore';
import { cache } from '../../services/cache';
import JavaSettings from './JavaSettings.vue';
import GeneralSettings from './GeneralSettings.vue';
import AdvancedSettings from './AdvancedSettings.vue';
import AuthSettings from './AuthSettings.vue';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));
vi.mock('../../utils/logger', () => ({ logError: vi.fn(), logWarn: vi.fn() }));

const calls = (name: string) => invoke.mock.calls.filter(([cmd]) => cmd === name);
let replies: Record<string, unknown>;
beforeEach(() => {
  cache.clear();
  localStorage.clear();
  replies = {
    get_config: { auto_match_java: true, auto_memory_enabled: false },
    get_custom_java_paths: [],
    get_jvm_advanced_options: { gcStrategy: 'auto', extraArgs: '', metaspaceSizeMb: null, metaspaceMaxSizeMb: null },
    get_effective_jvm_args: ['-Xmx4096M'],
  };
  invoke.mockReset().mockImplementation(async (cmd: string) => replies[cmd] ?? null);
});

it('在线目录未返回时已经列出本机 Java，手动查找会重新扫描', async () => {
  const catalog = Promise.withResolvers<unknown[]>();
  replies.get_java_download_options = catalog.promise;
  replies.find_java_installations_command = ['D:/java17/bin/java.exe'];
  replies.refresh_java_installations = ['D:/java21/bin/java.exe'];
  replies.validate_java_path = true;
  const page = mountComponent(JavaSettings);
  try {
    expect(page.text()).not.toContain('未检测到 Java');
    await settle();
    expect(page.text()).toContain('D:/java17/bin/java.exe');
    await page
      .findAll('button')
      .find((b) => b.text().includes('自动查找'))!
      .trigger('click');
    await settle();
    expect(calls('refresh_java_installations')).toHaveLength(1);
    expect(page.text()).toContain('D:/java21/bin/java.exe');
  } finally {
    catalog.resolve([]);
    page.unmount();
  }
});

it('保存隔离和线程数失败恢复原值，回退不重复提交', async () => {
  replies.get_game_dir = 'A';
  replies.get_download_threads = 8;
  replies.load_config_key = 'true';
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === 'save_config_key' || cmd === 'set_download_threads') throw new Error('read only');
    return replies[cmd] ?? null;
  });
  const page = mountComponent(GeneralSettings, { global: { stubs: { NetworkProxySettings: true } } });
  try {
    await settle();
    const toggle = page.get<HTMLInputElement>('input[type="checkbox"]');
    expect(toggle.element.checked).toBe(true);
    await toggle.setValue(false);
    await settle();
    expect(toggle.element.checked).toBe(true);
    expect(calls('save_config_key')).toHaveLength(1);
    expect(calls('save_config_key')[0][1]).toEqual({ key: 'versionIsolation', value: 'false' });
    const threads = page.get<HTMLInputElement>('input[type="number"]');
    await threads.setValue('12');
    await threads.trigger('blur');
    await settle();
    expect(threads.element.value).toBe('8');
    expect(calls('set_download_threads')).toHaveLength(1);
  } finally {
    page.unmount();
  }
});

it('粘贴参数后立刻切页也保存最后一次输入', async () => {
  const page = mountComponent(AdvancedSettings);
  await settle();
  expect(calls('set_jvm_advanced_options')).toHaveLength(0);
  await page.get('textarea').setValue('-Dfile.encoding=UTF-8');
  page.unmount();
  expect(calls('set_jvm_advanced_options')).toHaveLength(1);
  expect(calls('set_jvm_advanced_options')[0][1].options.extraArgs).toBe('-Dfile.encoding=UTF-8');
});

it('预览前保存更改，刷新后仍显示最新参数', async () => {
  const page = mountComponent(AdvancedSettings);
  try {
    await settle();
    await page.get('textarea').setValue('-Dexample=true');
    await page
      .findAll('button')
      .find((b) => b.text() === '预览')!
      .trigger('click');
    await settle();
    expect(calls('set_jvm_advanced_options')).toHaveLength(1);
    expect(page.text()).toContain('-Xmx4096M');
    replies.get_effective_jvm_args = ['-Xmx8192M'];
    await page
      .findAll('button')
      .find((b) => b.text() === '刷新')!
      .trigger('click');
    await settle();
    expect(page.text()).toContain('-Xmx8192M');
  } finally {
    page.unmount();
  }
});

it('同一账号重启后仍按 24 小时间隔刷新，换账号独立计时', async () => {
  const now = Date.now();
  const clock = vi.spyOn(Date, 'now').mockReturnValue(now);
  const start = async (uuid: string) => {
    replies.get_auth_status = { authType: 'microsoft', loggedIn: true, uuid, expiresAt: Date.now() / 1000 + 600 };
    await useAuthStore(createPinia()).init();
    await settle();
  };
  try {
    await start('one');
    clock.mockReturnValue(now + 23 * 3600_000);
    await start('one');
    expect(calls('refresh_skin_url')).toHaveLength(1);
    await start('two');
    expect(calls('refresh_skin_url')).toHaveLength(2);
    clock.mockReturnValue(now + 24 * 3600_000);
    await start('one');
    expect(calls('refresh_skin_url')).toHaveLength(3);
  } finally {
    clock.mockRestore();
  }
});

it('刚登录已获取玩家资料，回首页不再请求头像', async () => {
  const account = { authType: 'microsoft', loggedIn: true, uuid: 'one', expiresAt: Date.now() / 1000 + 600 };
  replies.complete_microsoft_login = account;
  replies.get_auth_status = account;
  const auth = useAuthStore(createPinia());
  await auth.completeMicrosoftLogin();
  await auth.init();
  expect(calls('refresh_skin_url')).toHaveLength(0);
});

it('反复进页面不重复拉取皮肤，用户点击刷新会更新有效凭据下的头像', async () => {
  const account = {
    authType: 'microsoft',
    loggedIn: true,
    username: 'Alex',
    uuid: 'one',
    expiresAt: Date.now() / 1000 + 600,
    skinUrl: 'https://textures.minecraft.net/texture/old',
  };
  replies.get_auth_status = account;
  replies.refresh_microsoft_auth = account;
  replies.refresh_skin_url = account.skinUrl;
  const page = mountComponent(AuthSettings);
  try {
    await settle();
    await useAuthStore().init();
    await settle();
    expect(calls('refresh_skin_url')).toHaveLength(1);
    const next = 'https://textures.minecraft.net/texture/new';
    replies.refresh_skin_url = next;
    await page
      .findAll('button')
      .find((b) => b.text() === '刷新')!
      .trigger('click');
    await settle();
    expect(calls('refresh_skin_url')).toHaveLength(2);
    expect(page.getComponent({ name: 'PlayerHead' }).props('skinUrl')).toBe(next);
  } finally {
    page.unmount();
  }
});
