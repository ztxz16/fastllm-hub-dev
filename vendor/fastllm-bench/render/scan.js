import decoder from 'jsqr';
import { parseShare } from '../core/share.js';
// jsQR ships a CommonJS function with a default-export declaration.
const jsQR = decoder;
export async function scanShare(file) {
    if (!/^image\/(?:png|jpeg|webp)$/i.test(file.type) || file.size > 12 * 1024 * 1024)
        throw Error('请选择 12 MB 以内的 PNG、JPG 或 WebP 图片。');
    const bitmap = await createImageBitmap(file);
    try {
        const scale = Math.min(1, 2000 / Math.max(bitmap.width, bitmap.height));
        const canvas = document.createElement('canvas');
        const w = (canvas.width = Math.round(bitmap.width * scale));
        const h = (canvas.height = Math.round(bitmap.height * scale));
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx || !w || !h)
            throw Error('无法读取图片。');
        ctx.drawImage(bitmap, 0, 0, w, h);
        // Speed cards place the code in the bottom right. Also accept screenshots and cropped codes.
        const crops = [[0, 0, w, h]];
        if (Math.abs(w / h - 1200 / 1032) < 0.03 || Math.abs(w / h - 1200 / 1380) < 0.03) {
            const size = Math.ceil(w * 0.33);
            crops.unshift([w - size, h - size, size, size]);
        }
        for (const [x, y, width, height] of crops) {
            const pixels = ctx.getImageData(x, y, width, height);
            const qr = jsQR(pixels.data, width, height, { inversionAttempts: 'dontInvert' });
            if (!qr)
                continue;
            const share = parseShare(qr.data);
            if (share)
                return share.code;
            throw Error('这个二维码不是有效的 FastLLM Hub 配置。请检查图片或更新 Hub。');
        }
        throw Error('未识别到二维码。请使用清晰原图，或直接粘贴配置码。');
    }
    finally {
        bitmap.close();
    }
}
