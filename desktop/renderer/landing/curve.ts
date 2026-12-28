/**
 * The app's curve (native/ui/src/curve.rs): the colour's edge, which goes through its points, high where there is more,
 * never over or under two of them on its way from one to the next.
 */
export type Point = readonly [x: number, y: number];
/** The path under a curve through points from left to right, flat past its ends, across `width` and down to `height`. */
export function under(points: readonly Point[], width: number, height: number): string {
  const step = points.slice(1).map(([x, y], i) => (y - points[i]![1]) / (x - points[i]![0]));
  // Flat at a crest, at a hollow and at its ends, else halfway between the two slopes there.
  const slope = points.map((_, i) => { const a = step[i - 1], b = step[i]; return a === undefined || b === undefined || a * b <= 0 ? 0 : Math.sign(a) * Math.min(Math.abs(a + b) / 2, 3 * Math.min(Math.abs(a), Math.abs(b))); });
  const n = (v: number) => +v.toFixed(2), first = points[0]!, last = points.at(-1)!;
  const along = points.slice(1).map(([x, y], i) => { const [u, v] = points[i]!, h = (x - u) / 3; return `C${n(u + h)} ${n(v + slope[i]! * h)} ${n(x - h)} ${n(y - slope[i + 1]! * h)} ${n(x)} ${n(y)}`; }).join("");
  return `M0 ${n(first[1])}L${n(first[0])} ${n(first[1])}${along}L${width} ${n(last[1])}V${height}H0Z`;
}
