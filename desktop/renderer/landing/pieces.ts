/** A cube come apart, for its entrance and as it is solved: the pieces of a scene away from each other, each turned on itself. */
import { SLOTS } from "../../../src/shared/cube";
import { CUBE_BODY, type CubeOrientation, type CubeScene, type CubeShape } from "../../../src/shared/cubeScene";

type V = number[];
/** The stickers of each piece: those of its first one's place. */
const STICKERS = SLOTS.map((slot, i) => ({ ...slot, i })),
  PIECES = STICKERS.map(({ p }) => STICKERS.filter((other) => other.p.join() === p.join())).filter(([first], i) => first!.i === i);
const SIDES = [0, 1, 2].flatMap((axis) => [-1, 1].map((sign) => ({ axis, sign })));
const AROUND = [[-1, -1], [1, -1], [1, 1], [-1, 1]] as const;
/** Where the eye is, in front of the cube (cubeScene.ts). */
const EYE = 15;

function turned(v: V, axis: number, angle: number): V {
  const out = [...v], a = (axis + 1) % 3, b = (axis + 2) % 3;
  out[a] = Math.cos(angle) * v[a]! - Math.sin(angle) * v[b]!;
  out[b] = Math.sin(angle) * v[a]! + Math.cos(angle) * v[b]!;
  return out;
}
/** A point of a square's plane: `axis` across it at `at`, `a` and `b` along. */
const on = (axis: number, at: number, a: number, b: number) => {
  const v = [0, 0, 0];
  v[axis] = at;
  v[(axis + 1) % 3] = a;
  v[(axis + 2) % 3] = b;
  return v;
};

/** The scene's cube after `moves` whole moves, its pieces `apart`: 0 together, 1 a cube's width across twice as wide. */
export function apartShapes(scene: CubeScene, moves: number, orientation: CubeOrientation, apart: number): CubeShape[] {
  const state = scene.states[Math.round(moves)]!;
  const camera = (v: V) => [0, 1, 2].map((k) => orientation[0]![k]! * v[0]! + orientation[1]![k]! * v[1]! + orientation[2]![k]! * v[2]!);
  const project = (v: V) => [(v[0]! * EYE) / (EYE - v[2]!), (v[1]! * EYE) / (EYE - v[2]!)];
  return PIECES.map((stickers, i) => {
    const middle = stickers[0]!.p.map((v) => v * (1 + apart)), angle = apart ** 2 * (i % 2 ? 0.55 : -0.55);
    // Turned only once there is room to: two pieces never go through each other.
    // A point or a direction of the piece, as it is turned; a point is then put where the piece is.
    const way = (v: V) => camera(turned(turned(v, i % 3, angle), (i + 1) % 3, angle * 0.7));
    const centre = camera(middle), point = (v: V) => way(v).map((c, k) => c + centre[k]!);
    const seen = (axis: number, sign: number) => {
      const normal = way(on(axis, sign, 0, 0)), at = point(on(axis, sign / 2, 0, 0));
      return normal[0]! * -at[0]! + normal[1]! * -at[1]! + normal[2]! * (EYE - at[2]!) > 0;
    };
    const shapes: CubeShape[] = [];
    for (const { axis, sign } of SIDES) {
      if (!seen(axis, sign)) continue;
      const points = [...AROUND, AROUND[0]].map(([a, b]) => project(point(on(axis, sign / 2, a / 2, b / 2))));
      shapes.push({ points, color: CUBE_BODY, line: false }, { points, color: CUBE_BODY, line: true });
    }
    for (const { p, n, i: slot } of stickers) {
      const axis = n.findIndex((v) => v !== 0), sign = n[axis]!;
      if (!seen(axis, sign)) continue;
      const u = p[(axis + 1) % 3]!, v = p[(axis + 2) % 3]!;
      // As cubeShapes draws them: to the cube's edge on its outside, a gap and a round corner elsewhere.
      const points = AROUND.flatMap(([a, b]) => {
        const x = a === u ? 0.5 : 0.45, y = b === v ? 0.5 : 0.45, round = a === u || b === v ? 0.02 : u && v ? 0.12 : 0.26;
        const from = Math.atan2(b, a) - Math.PI / 4;
        return Array.from({ length: 6 }, (_, step) => {
          const at = from + (Math.PI / 10) * step;
          return project(point(on(axis, sign / 2, a * (x - round) + Math.cos(at) * round, b * (y - round) + Math.sin(at) * round)));
        });
      });
      shapes.push({ points, color: scene.colors[state[slot]!]!, line: false });
    }
    return { depth: centre[2]!, shapes };
  }).sort((a, b) => a.depth - b.depth).flatMap(({ shapes }) => shapes);
}
