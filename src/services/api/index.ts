/**
 * Tauri 业务接口入口
 * 同时提供按业务领域命名的导出和聚合对象 `api`。
 */
import { versionApi } from './version';
import { instanceApi } from './instance';
import { loaderApi } from './loader';
import { javaApi } from './java';
import { configApi } from './config';
import { saveApi } from './save';
import { logApi } from './log';
import { screenshotApi } from './screenshot';
import { userApi } from './user';
import { modpackApi } from './modpack';
import { modApi } from './mod';
import { curseforgeApi } from './curseforge';
import { resourcePackApi } from './resource-pack';
import { shaderPackApi } from './shader-pack';

export {
  versionApi,
  instanceApi,
  loaderApi,
  javaApi,
  configApi,
  saveApi,
  logApi,
  screenshotApi,
  userApi,
  modpackApi,
  modApi,
  curseforgeApi,
  resourcePackApi,
  shaderPackApi,
};

export const api = {
  version: versionApi,
  instance: instanceApi,
  loader: loaderApi,
  java: javaApi,
  config: configApi,
  save: saveApi,
  log: logApi,
  screenshot: screenshotApi,
  user: userApi,
  modpack: modpackApi,
  mod: modApi,
  curseforge: curseforgeApi,
  resourcePack: resourcePackApi,
  shaderPack: shaderPackApi,
};

export default api;
