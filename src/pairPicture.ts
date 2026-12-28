// The QR code two computers meet with, as a picture: drawn on one, read on the
// other.

/** Points a square of the code is drawn with, and the empty squares around it. */
const POINTS = 8;
const QUIET = 4;
/** Larger pictures (a photo, a whole screen) are made smaller before reading. */
const MOST = 4096;

export function drawCode(canvas: HTMLCanvasElement, side: number, squares: string): void {
  const size = (side + 2 * QUIET) * POINTS;
  canvas.width = size;
  canvas.height = size;
  const g = canvas.getContext("2d");
  if (!g) return;
  g.fillStyle = "#fff";
  g.fillRect(0, 0, size, size);
  g.fillStyle = "#000";
  for (let i = 0; i < squares.length; i++) {
    if (squares[i] !== "1") continue;
    g.fillRect(((i % side) + QUIET) * POINTS, (Math.floor(i / side) + QUIET) * POINTS, POINTS, POINTS);
  }
}

/** A picture as the core reads it: its width in four bytes, least first, then
 * how light each point is. */
export function lightBytes(width: number, rgba: Uint8ClampedArray): Uint8Array {
  const bytes = new Uint8Array(4 + rgba.length / 4);
  new DataView(bytes.buffer).setUint32(0, width, true);
  for (let i = 0; i < rgba.length; i += 4) {
    bytes[4 + i / 4] = (rgba[i] * 77 + rgba[i + 1] * 150 + rgba[i + 2] * 29) >> 8;
  }
  return bytes;
}

/** Null for a file that is no picture this app can show. */
export async function lightness(picture: Blob): Promise<Uint8Array | null> {
  const image = await createImageBitmap(picture).catch(() => null);
  if (!image) return null;
  const scale = Math.min(1, MOST / Math.max(image.width, image.height));
  const width = Math.max(1, Math.round(image.width * scale));
  const height = Math.max(1, Math.round(image.height * scale));
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const g = canvas.getContext("2d", { willReadFrequently: true });
  if (!g) throw new Error("no canvas");
  // A picture with nothing behind it is read as on paper.
  g.fillStyle = "#fff";
  g.fillRect(0, 0, width, height);
  g.drawImage(image, 0, 0, width, height);
  image.close();
  return lightBytes(width, g.getImageData(0, 0, width, height).data);
}
