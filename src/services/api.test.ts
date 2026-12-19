import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: invokeMock }));

import { CACHE_MISS, CacheKeys, cache } from './cache';
import { loaderApi, instanceApi, modpackApi, versionApi, modApi, resourcePackApi, shaderPackApi } from './api';

const gameDirInfoKey = `${CacheKeys.CONFIG}:game_dir_info`;

function seedGameDirInfoCache() {
  cache.set(gameDirInfoKey, { path: 'D:/mc', versions: ['1.20.1'] });
}

describe('game dir info cache invalidation', () => {
  beforeEach(() => {
    cache.clear();
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
  });

  it.each([
    ['创建实例', () => instanceApi.createInstance('new-instance', '1.20.1')],
    ['删除实例', () => instanceApi.deleteInstance('old-instance', 'preview')],
    ['重命名实例', () => instanceApi.renameInstance('old-instance', 'new-instance')],
    ['下载版本', () => versionApi.downloadVersion('1.20.1')],
    [
      '安装整合包',
      () =>
        modpackApi.installModrinthModpack({
          modpack_id: 'project',
          version_id: 'version',
          instance_name: 'pack',
          install_path: 'D:/mc',
        }),
    ],
  ])('%s后失效已安装版本缓存', async (_label, run) => {
    seedGameDirInfoCache();

    await run();

    expect(cache.get(gameDirInfoKey)).toBe(CACHE_MISS);
  });
});
it('不缓存加载器查询失败的结果', async () => {
  cache.clear();
  const data = { forge: true, fabric: false, neoforge: false, quilt: false };
  invokeMock
    .mockReset()
    .mockResolvedValueOnce({ ...data, forge: null })
    .mockResolvedValueOnce(data);
  expect((await loaderApi.getAvailableLoaders('1.12.2')).forge).toBeNull();
  expect((await loaderApi.getAvailableLoaders('1.12.2')).forge).toBe(true);
  await loaderApi.getAvailableLoaders('1.12.2');
  expect(invokeMock).toHaveBeenCalledTimes(2);
});

it('手动刷新版本列表时跳过缓存并更新后续读取', async () => {
  cache.clear();
  invokeMock
    .mockReset()
    .mockResolvedValueOnce({ versions: [1] })
    .mockResolvedValueOnce({ versions: [2] });
  expect(await versionApi.getVersions()).toEqual({ versions: [1] });
  expect(await versionApi.getVersions(true)).toEqual({ versions: [2] });
  expect(await versionApi.getVersions()).toEqual({ versions: [2] });
  expect(invokeMock).toHaveBeenCalledTimes(2);
});

it.each([
  ['update_modrinth_mod', modApi.updateMod],
  ['update_modrinth_resource_pack', resourcePackApi.updateResourcePack],
  ['update_modrinth_shader_pack', shaderPackApi.updateShaderPack],
] as const)('向 %s 传递检查更新时的原文件摘要', async (command, update) => {
  invokeMock.mockReset().mockResolvedValue(undefined);
  await update('Sky', 'old', 'new', 'original', 'folder');
  expect(invokeMock).toHaveBeenCalledWith(command, {
    instanceName: 'Sky',
    fileName: 'old',
    versionId: 'new',
    expectedSha1: 'original',
    target: 'folder',
  });
});
