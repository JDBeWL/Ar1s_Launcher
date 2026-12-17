import { expect, it } from 'vitest';
import { wallpaperColors } from './wallpaper';

it('合并相近色相，忽略透明像素，让主色优先于纯白边框', () => {
  const pixels = new Uint8ClampedArray([
    255, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 20, 120, 240, 255, 22, 120, 240, 255, 30, 140, 245, 255, 255,
    156, 0, 255,
  ]);
  expect(wallpaperColors(pixels)).toEqual(['#1578F0', '#FF9C00', '#FFFFFF']);
});

it('灰度图保留最常见的中性灰，全透明图没有候选色', () => {
  expect(wallpaperColors(new Uint8ClampedArray([0, 0, 0, 255, 88, 88, 88, 255]))).toEqual(['#585858']);
  expect(wallpaperColors(new Uint8ClampedArray(16))).toEqual([]);
});
