import { describe, expect, it } from "vitest";
import { places, verdict } from "./diff";

const [W, H] = [160, 80];

function image(paint: [number, number, number, number][] = [], colour = 0): Uint8ClampedArray {
  const px = new Uint8ClampedArray(W * H * 4).fill(255);
  for (const [x, y, w, h] of paint)
    for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) px.set([colour, colour, colour, 255], (j * W + i) * 4);
  return px;
}

describe("differences between pictures", () => {
  it("finds none in equal pictures, nor in faint noise", () => {
    expect(places(image(), image(), W, H)).toEqual([]);
    expect(places(image(), image([[0, 0, W, H]], 240), W, H)).toEqual([]);
    expect(places(image(), image([[10, 10, 1, 2]]), W, H)).toEqual([]);
  });

  it("joins what touches and separates what does not", () => {
    const boxes = places(image(), image([
      [8, 8, 16, 8],
      [24, 16, 8, 8],
      [120, 56, 16, 16],
    ]), W, H);
    expect(boxes).toEqual([
      { x: 8 / W, y: 8 / H, w: 24 / W, h: 16 / H },
      { x: 120 / W, y: 56 / H, w: 16 / W, h: 16 / H },
    ]);
  });

  it("says it in words", () => {
    expect(verdict(0, "main")).toBe("Looks the same as main");
    expect(verdict(1, "main")).toBe("Looks different from main in 1 place");
    expect(verdict(30, "main")).toBe("Looks different from main all over");
  });
});
