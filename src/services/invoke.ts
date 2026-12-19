/**
 * Tauri 命令调用层
 * 统一命令的等待时限，并将后端错误转换为带稳定错误码和本地化消息的 LauncherCommandError。
 */
import { invoke } from '@tauri-apps/api/core';
import { hasTranslation, rawTranslation, translate, translateList } from '../i18n';
import { logWarn } from '../utils/logger';

export const DEFAULT_COMMAND_TIMEOUT_MS = 120_000;

export interface InvokeCommandOptions {
  /** 等待时间（毫秒）。省略时使用默认值，非正值表示不限时。 */
  timeoutMs?: number;
}

/** 下载、安装和浏览器授权等耗时不可预估的命令可显式关闭超时。 */
export const NO_TIMEOUT: InvokeCommandOptions = { timeoutMs: 0 };

export class LauncherCommandError extends Error {
  readonly command: string;
  readonly code: string;
  /** 按词条中的数字下标插值，顺序与后端序列化的 `params` 一致。 */
  readonly params: string[];
  readonly raw: unknown;

  constructor(command: string, code: string, message: string, raw: unknown, params: string[] = []) {
    super(message);
    this.name = 'LauncherCommandError';
    this.command = command;
    this.code = code;
    this.params = params;
    this.raw = raw;
  }

  get cancelled(): boolean {
    return this.code === 'cancelled';
  }
}

const BACKEND_ERROR_KEY_PREFIX = 'errors.backend.';

function extractCode(error: unknown): string | null {
  if (!error || typeof error !== 'object' || !('code' in error)) return null;
  const code = (error as { code: unknown }).code;
  if (code == null) return null;
  return typeof code === 'string' ? code : String(code);
}

function extractParams(error: unknown): string[] {
  if (!error || typeof error !== 'object' || !('params' in error)) return [];
  const params = (error as { params: unknown }).params;
  if (!Array.isArray(params)) return [];
  return params.map((value) => (value == null ? '' : String(value)));
}

/** 缺少词条或插值参数时返回 null，由调用方显示后端原文。 */
function localizeBackendError(code: string | null, params: string[], rawMessage: string): string | null {
  if (!code) return null;
  if (code === 'custom') {
    return translateList(`${BACKEND_ERROR_KEY_PREFIX}custom`, [rawMessage]);
  }

  const key = `${BACKEND_ERROR_KEY_PREFIX}${code}`;
  if (!hasTranslation(key)) return null;

  // 占位符可能重复或跳号，所需参数个数由最大下标决定。
  const template = rawTranslation(key);
  const placeholderIndexes = template ? [...template.matchAll(/\{(\d+)\}/g)].map((m) => Number(m[1])) : [];
  const required = placeholderIndexes.length > 0 ? Math.max(...placeholderIndexes) + 1 : 0;
  if (params.length < required) return null;

  return translateList(key, params);
}

function extractMessage(error: unknown): string {
  const fallback = translate('errors.globalUnknown');
  if (error instanceof Error) return error.message || fallback;
  if (typeof error === 'string') return error.trim() || fallback;
  if (error && typeof error === 'object') {
    const record = error as Record<string, unknown>;
    if (typeof record.message === 'string' && record.message.trim()) return record.message;
    if (record.message != null) return String(record.message);
    try {
      return JSON.stringify(error);
    } catch {
      return fallback;
    }
  }
  return error == null ? fallback : String(error);
}

/** 保留原始错误供诊断。没有后端错误码的异常统一标记为 `ipc`。 */
export function normalizeCommandError(command: string, error: unknown): LauncherCommandError {
  if (error instanceof LauncherCommandError) return error;

  const code = extractCode(error);
  const params = extractParams(error);
  const rawMessage = extractMessage(error);

  return new LauncherCommandError(
    command,
    code ?? 'ipc',
    localizeBackendError(code, params, rawMessage) ?? rawMessage,
    error,
    params,
  );
}

export function commandTimeoutMs(override?: number): number {
  if (override === undefined) return DEFAULT_COMMAND_TIMEOUT_MS;
  return Math.max(0, override);
}

/**
 * 超时只结束前端等待，后端命令仍可能完成。重试写操作前需确认上一次的执行结果。
 * @throws {LauncherCommandError} 命令失败、取消或超时时抛出，调用方可通过 `code` 区分原因。
 */
export async function invokeCommand<T>(
  command: string,
  args?: Record<string, unknown>,
  options: InvokeCommandOptions = {},
): Promise<T> {
  const timeoutMs = commandTimeoutMs(options.timeoutMs);
  let timer: ReturnType<typeof setTimeout> | undefined;

  try {
    const request = invoke<T>(command, args);
    if (timeoutMs === 0) {
      return await request;
    }

    const timeout = new Promise<never>((_resolve, reject) => {
      timer = setTimeout(() => {
        reject(
          new LauncherCommandError(
            command,
            'timeout',
            translate('errors.commandTimeout', {
              command,
              seconds: Math.ceil(timeoutMs / 1000),
            }),
            { timeoutMs },
          ),
        );
      }, timeoutMs);
    });

    return await Promise.race([request, timeout]);
  } catch (error) {
    const normalized = normalizeCommandError(command, error);
    if (!normalized.cancelled) {
      logWarn(translate('errors.commandFailed', { command }), normalized, 'Invoke');
    }
    throw normalized;
  } finally {
    if (timer !== undefined) clearTimeout(timer);
  }
}
