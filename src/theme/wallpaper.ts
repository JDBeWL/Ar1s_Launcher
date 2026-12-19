/** 壁纸取色将缩放后的图像像素转换为可用于主题预览的候选种子色。 */
import { HCT, sRGB } from 'colorjs.io/fn';

const SAMPLE_SIZE = 64;
export const MAX_WALLPAPER_COLORS = 5;

/** 合并近似像素，再按面积、彩度和明度选出不同色相，避免天空的渐变占满候选位。 */
export function wallpaperColors(pixels: Uint8ClampedArray): string[] {
  const bins = new Map<number, { r: number; g: number; b: number; count: number }>();
  for (let i = 0; i + 3 < pixels.length; i += 4) {
    if (pixels[i + 3] < 128) continue;
    const r = pixels[i],
      g = pixels[i + 1],
      b = pixels[i + 2];
    const key = ((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4);
    const bin = bins.get(key) ?? { r: 0, g: 0, b: 0, count: 0 };
    bin.r += r;
    bin.g += g;
    bin.b += b;
    bin.count++;
    bins.set(key, bin);
  }

  const ranked = Array.from(bins.values(), ({ r, g, b, count }) => {
    const rgb = [r, g, b].map((v) => Math.round(v / count));
    const [h, c, t] = HCT.from(sRGB, [rgb[0] / 255, rgb[1] / 255, rgb[2] / 255]);
    const chroma = c ?? 0;
    const tone = t ?? 0;
    const score = count * (0.1 + Math.min(1, chroma / 40)) * (tone < 10 || tone > 95 ? 0.2 : 1);
    const hex =
      '#' +
      rgb
        .map((v) => v.toString(16).padStart(2, '0'))
        .join('')
        .toUpperCase();
    return { hex, score, hue: h ?? 0, gray: chroma < 8 };
  }).sort((a, b) => b.score - a.score);

  const distinct: typeof ranked = [];
  for (const candidate of ranked) {
    const similar = distinct.some((color) => {
      if (color.gray || candidate.gray) return color.gray === candidate.gray;
      const delta = Math.abs(color.hue - candidate.hue);
      return Math.min(delta, 360 - delta) < 25;
    });
    if (!similar) distinct.push(candidate);
    if (distinct.length === MAX_WALLPAPER_COLORS) break;
  }
  return distinct.map((color) => color.hex);
}

export async function extractWallpaperColors(file: File) {
  const bitmap = await createImageBitmap(file, { resizeWidth: SAMPLE_SIZE, resizeHeight: SAMPLE_SIZE });
  try {
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = SAMPLE_SIZE;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('Canvas unavailable');
    ctx.drawImage(bitmap, 0, 0, SAMPLE_SIZE, SAMPLE_SIZE);
    return wallpaperColors(ctx.getImageData(0, 0, SAMPLE_SIZE, SAMPLE_SIZE).data);
  } finally {
    bitmap.close();
  }
}
