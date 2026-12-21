// Where two pictures of the same page differ (ADR-0004): the pictures are
// compared in small cells, and touching cells become one place.

export interface Box {
  /** Shares of the picture, from 0 to 1. */
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Side of a cell, in pixels of the compared size. */
const CELL = 8;
/** How different a pixel must be, from 0 to 255, to count. */
const PIXEL = 24;
/** How many pixels of a cell must differ: fewer is anti-aliasing. */
const COUNT = 3;
/** Cells this close belong to the same place. */
const REACH = 2;

/** The places where two RGBA images of the same size differ, top first. */
export function places(a: Uint8ClampedArray, b: Uint8ClampedArray, width: number, height: number): Box[] {
  const cols = Math.ceil(width / CELL);
  const rows = Math.ceil(height / CELL);
  const hits = new Uint16Array(cols * rows);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = (y * width + x) * 4;
      const d = Math.max(Math.abs(a[i] - b[i]), Math.abs(a[i + 1] - b[i + 1]), Math.abs(a[i + 2] - b[i + 2]));
      if (d > PIXEL) hits[Math.floor(y / CELL) * cols + Math.floor(x / CELL)]++;
    }
  }
  const seen = new Uint8Array(cols * rows);
  const out: Box[] = [];
  for (let start = 0; start < hits.length; start++) {
    if (seen[start] || hits[start] < COUNT) continue;
    let [x0, y0, x1, y1] = [cols, rows, 0, 0];
    const todo = [start];
    seen[start] = 1;
    while (todo.length) {
      const c = todo.pop()!;
      const cx = c % cols;
      const cy = Math.floor(c / cols);
      x0 = Math.min(x0, cx);
      y0 = Math.min(y0, cy);
      x1 = Math.max(x1, cx);
      y1 = Math.max(y1, cy);
      for (let ny = Math.max(0, cy - REACH); ny <= Math.min(rows - 1, cy + REACH); ny++) {
        for (let nx = Math.max(0, cx - REACH); nx <= Math.min(cols - 1, cx + REACH); nx++) {
          const n = ny * cols + nx;
          if (!seen[n] && hits[n] >= COUNT) {
            seen[n] = 1;
            todo.push(n);
          }
        }
      }
    }
    out.push({
      x: (x0 * CELL) / width,
      y: (y0 * CELL) / height,
      w: (Math.min(width, (x1 + 1) * CELL) - x0 * CELL) / width,
      h: (Math.min(height, (y1 + 1) * CELL) - y0 * CELL) / height,
    });
  }
  return out;
}

/** "Looks the same as main", "Looks different from main in 3 places". */
export function verdict(n: number, than: string): string {
  if (n === 0) return `Looks the same as ${than}`;
  if (n > 9) return `Looks different from ${than} all over`;
  return `Looks different from ${than} in ${n} ${n === 1 ? "place" : "places"}`;
}

const SIZE: [number, number] = [640, 400];

async function pixels(url: string): Promise<Uint8ClampedArray> {
  const img = new Image();
  img.src = url;
  await img.decode();
  const canvas = document.createElement("canvas");
  [canvas.width, canvas.height] = SIZE;
  const c = canvas.getContext("2d", { willReadFrequently: true })!;
  c.drawImage(img, 0, 0, ...SIZE);
  return c.getImageData(0, 0, ...SIZE).data;
}

/** Compares two pictures by their addresses. */
export async function compare(a: string, b: string): Promise<Box[]> {
  const [x, y] = await Promise.all([pixels(a), pixels(b)]);
  return places(x, y, ...SIZE);
}
