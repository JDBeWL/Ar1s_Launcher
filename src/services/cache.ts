/**
 * 前端内存缓存
 * 条目按写入时间过期，容量不足时按最近使用顺序淘汰。
 */
import { logDebug } from '../utils/logger';

interface CacheEntry<T> {
  data: T;
  timestamp: number;
  expiresAt: number;
}

/** `null` 和 `undefined` 都可以是有效的缓存结果，只有此标记表示未命中。 */
export const CACHE_MISS = Symbol('CACHE_MISS');

class MemoryCache {
  private cache = new Map<string, CacheEntry<unknown>>();
  private defaultTTL = 5 * 60 * 1000;
  private maxSize = 200;

  /** 读取和写入均将键移到 Map 尾部，因此首项是最久未使用的条目。 */
  private evictOldest(): void {
    const oldestKey = this.cache.keys().next();
    if (!oldestKey.done) {
      this.cache.delete(oldestKey.value);
    }
  }

  get<T>(key: string): T | typeof CACHE_MISS {
    const entry = this.cache.get(key);

    if (!entry) {
      return CACHE_MISS;
    }

    if (Date.now() > entry.expiresAt) {
      this.cache.delete(key);
      return CACHE_MISS;
    }

    entry.timestamp = Date.now();

    this.cache.delete(key);
    this.cache.set(key, entry);

    return entry.data as T;
  }

  /** `ttl` 以毫秒为单位，从本次写入开始计算，读取不会延长有效期。 */
  set<T>(key: string, data: T, ttl?: number): void {
    if (this.cache.size >= this.maxSize) {
      this.evictOldest();
    }
    const now = Date.now();
    // Map.set 覆盖已有键时会保留原位置。
    this.cache.delete(key);
    this.cache.set(key, {
      data,
      timestamp: now,
      expiresAt: now + (ttl ?? this.defaultTTL),
    });
  }

  delete(key: string): boolean {
    return this.cache.delete(key);
  }

  deleteByPrefix(prefix: string): number {
    let count = 0;
    for (const key of this.cache.keys()) {
      if (key.startsWith(prefix)) {
        this.cache.delete(key);
        count++;
      }
    }
    return count;
  }

  clear(): void {
    this.cache.clear();
  }

  cleanup(): number {
    const now = Date.now();
    let count = 0;

    for (const [key, entry] of this.cache.entries()) {
      if (now > entry.expiresAt) {
        this.cache.delete(key);
        count++;
      }
    }

    return count;
  }

  get size(): number {
    return this.cache.size;
  }
}

export const cache = new MemoryCache();

export const CacheKeys = {
  VERSIONS: 'versions',
  JAVA: 'java',
  LOADERS: 'loaders',
  CONFIG: 'config',
} as const;

/** 只缓存成功返回的结果。并发未命中时各自调用 `fetcher`，需要合并请求时由 `fetcher` 处理。 */
export async function withCache<T>(key: string, fetcher: () => Promise<T>, ttl?: number): Promise<T> {
  const cached = cache.get<T>(key);
  if (cached !== CACHE_MISS) {
    return cached;
  }

  const data = await fetcher();
  cache.set(key, data, ttl);

  return data;
}

if (typeof window !== 'undefined') {
  setInterval(
    () => {
      const cleaned = cache.cleanup();
      if (cleaned > 0) {
        logDebug(`Cleaned ${cleaned} expired entries`, 'Cache');
      }
    },
    5 * 60 * 1000,
  );
}
