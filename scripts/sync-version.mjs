#!/usr/bin/env node
/**
 * 以 `package.json` 为版本来源，检查 Rust、Tauri 和两份 README 中的版本号。
 * 仅在指定 `--write` 时修改文件。
 */

import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const PACKAGE_JSON = path.join(root, 'package.json');
const CARGO_TOML = path.join(root, 'src-tauri', 'Cargo.toml');
const TAURI_CONF = path.join(root, 'src-tauri', 'tauri.conf.json');
const READMES = [path.join(root, 'README.md'), path.join(root, 'README.zh-CN.md')];

/** 只读取 `[package]` 下的 `version`，忽略依赖版本和 `rust-version`。未找到时返回 null。 */
export function readCargoVersion(text) {
  let inPackage = false;
  for (const line of text.split(/\r?\n/)) {
    const section = line.match(/^\s*\[([^\]]+)\]/);
    if (section) {
      inPackage = section[1].trim() === 'package';
      continue;
    }
    if (!inPackage) continue;
    const match = line.match(/^\s*version\s*=\s*"([^"]+)"/);
    if (match) return match[1];
  }
  return null;
}

export function rewriteCargoVersion(text, version) {
  let inPackage = false;
  return text
    .split(/\r?\n/)
    .map((line) => {
      const section = line.match(/^\s*\[([^\]]+)\]/);
      if (section) {
        inPackage = section[1].trim() === 'package';
        return line;
      }
      if (inPackage && /^\s*version\s*=\s*"/.test(line)) {
        return line.replace(/^(\s*version\s*=\s*")[^"]+(")/, `$1${version}$2`);
      }
      return line;
    })
    .join('\n');
}

/** 读取 README 中的版本徽章，未匹配时返回 null。 */
export function readReadmeBadge(text) {
  const match = text.match(/img\.shields\.io\/badge\/version-([0-9A-Za-z.\-+]+)-/);
  return match ? match[1] : null;
}

export function rewriteReadmeBadge(text, version) {
  return text.replace(/(img\.shields\.io\/badge\/version-)[0-9A-Za-z.\-+]+(-)/, `$1${version}$2`);
}

/** 假定应用版本是首个 `version` 字段。局部替换可保留配置文件的其余格式。 */
export function rewriteTauriVersion(text, version) {
  return text.replace(/("version"\s*:\s*")[^"]*(")/, `$1${version}$2`);
}

function main() {
  const write = process.argv.includes('--write');

  const pkg = JSON.parse(readFileSync(PACKAGE_JSON, 'utf8'));
  const expected = pkg.version;
  if (typeof expected !== 'string' || !/^\d+\.\d+\.\d+/.test(expected)) {
    console.error(`✗ package.json 的 version 不是合法语义化版本：${JSON.stringify(expected)}`);
    process.exit(1);
  }

  const problems = [];

  const cargoText = readFileSync(CARGO_TOML, 'utf8');
  const cargoVersion = readCargoVersion(cargoText);
  if (cargoVersion !== expected) {
    problems.push(`src-tauri/Cargo.toml 是 ${cargoVersion ?? '(未找到)'}，应为 ${expected}`);
    if (write) writeFileSync(CARGO_TOML, rewriteCargoVersion(cargoText, expected));
  }

  const tauriText = readFileSync(TAURI_CONF, 'utf8');
  const tauriVersion = JSON.parse(tauriText).version;
  if (tauriVersion !== expected) {
    problems.push(`src-tauri/tauri.conf.json 是 ${tauriVersion ?? '(未找到)'}，应为 ${expected}`);
    if (write) writeFileSync(TAURI_CONF, rewriteTauriVersion(tauriText, expected));
  }

  for (const readme of READMES) {
    let text;
    try {
      text = readFileSync(readme, 'utf8');
    } catch {
      continue;
    }
    const badge = readReadmeBadge(text);
    if (badge !== expected) {
      problems.push(`${path.basename(readme)} 的版本 badge 是 ${badge ?? '(未找到)'}，应为 ${expected}`);
      if (write) writeFileSync(readme, rewriteReadmeBadge(text, expected));
    }
  }

  if (problems.length === 0) {
    console.log(`✓ 版本号一致：${expected}`);
    return;
  }

  for (const problem of problems) {
    console.error(`✗ ${problem}`);
  }

  if (write) {
    console.log(`\n已把以上位置统一为 ${expected}，请检查 diff 后提交。`);
    return;
  }

  console.error('\n运行 `pnpm version:sync` 让它们与 package.json 一致，或手动修改。');
  process.exit(1);
}

// 作为模块导入时只提供解析和改写函数，避免触发文件操作或退出进程。
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
