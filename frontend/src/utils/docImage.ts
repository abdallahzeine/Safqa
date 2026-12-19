export function decodeBase64(bits: string): Uint8Array {
  const binary = atob(bits);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

export function bitsToRgba(width: number, height: number, bytes: Uint8Array): Uint8ClampedArray {
  const rowBytes = Math.ceil(width / 8);
  const rgba = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    const rowOffset = y * rowBytes;
    const pixelRow = y * width;
    for (let x = 0; x < width; x++) {
      const byte = bytes[rowOffset + (x >> 3)] ?? 0;
      const shade = (byte & (0x80 >> (x & 7))) !== 0 ? 0 : 255;
      const offset = (pixelRow + x) * 4;
      rgba[offset] = shade;
      rgba[offset + 1] = shade;
      rgba[offset + 2] = shade;
      rgba[offset + 3] = 255;
    }
  }
  return rgba;
}

export function previewCssSize(width: number, height: number): { width: number; height: number } {
  return { width: width / 2, height: height / 2 };
}
