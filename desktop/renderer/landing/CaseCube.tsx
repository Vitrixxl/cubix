/**
 * A case of the first two layers as the native app draws it (native/ui/src/cube3d.rs): the pair the case is about in full
 * colour, the rest of the two layers faded into the deep colour, the last layer in that colour's own hue. Plain SVG,
 * three faces of nine stickers, light enough to be written in the page's HTML. `solveCase` (player.ts) plays its solution over it.
 */
import type { Ref } from "react";
import { SLOTS, applyAlg, faceOfSlot, solved, uprightRotation, type Face } from "../../../src/shared/cube";
import { clsx as cn } from "cn/lite";

/** The app's stickers, yellow on top and blue in front. */
export const STICKER: Record<Face, string> = { U: "#ffd95c", D: "#fff2ee", F: "#5c93ff", B: "#3ecf8e", R: "#f2465f", L: "#ff8d2a" };
/** The faces of the piece each sticker belongs to, by the sticker's solved slot. */
const PIECE = SLOTS.map(({ p }) => SLOTS.filter((s) => s.p.every((v, i) => v === p[i])).map((s) => s.face));

export function fill(sticker: number) {
  const faces = PIECE[sticker]!, colour = STICKER[faceOfSlot(sticker)];
  if (faces.includes("U")) return "var(--cube-hidden)";
  return faces.length > 1 && faces.includes("F") && faces.includes("R") ? colour : `color-mix(in srgb, var(--deep), ${colour})`;
}

/** A point of the cube (its faces at ±1.5) on the picture, seen from above its front right edge. */
function project([x, y, z]: readonly number[]): [number, number] {
  const turn = Math.PI / 4, tilt = 0.55;
  const across = x! * Math.cos(turn) - z! * Math.sin(turn), depth = x! * Math.sin(turn) + z! * Math.cos(turn);
  const up = y! * Math.cos(tilt) - depth * Math.sin(tilt), near = y! * Math.sin(tilt) + depth * Math.cos(tilt);
  const k = 15 / (15 - near);
  return [across * k * 20, -up * k * 20];
}
/** A closed path through `points`, each corner rounded by its share of the sides it joins. */
function path(points: [number, number][], round: number[]) {
  const to = (a: [number, number], b: [number, number], k: number) => [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k].map((v) => v.toFixed(1)).join(" ");
  return points.map((p, i) => {
    const r = round[i]!, before = points[(i + points.length - 1) % points.length]!, after = points[(i + 1) % points.length]!;
    return `${i ? "L" : "M"}${to(p, before, r)}Q${to(p, p, 0)} ${to(p, after, r)}`;
  }).join("") + "Z";
}
/** The three faces in sight: the axis across them, and the two along them. */
const SIGHT: [Face, number, number, number][] = [["U", 1, 0, 2], ["F", 2, 0, 1], ["R", 0, 2, 1]];
const AROUND = [[-1, -1], [1, -1], [1, 1], [-1, 1]] as const;

/** A case's setup, its cube then turned the usual way up when it ends on a turn of the whole cube. */
export const upright = (setup: string) => `${setup} ${uprightRotation(applyAlg(solved(3), setup)) ?? ""}`.trim();

/** How far past the picture's sides the solving cube is drawn, in the picture's units: its corners swing out. */
export const ROOM = 16;

export function CaseCube({ setup, canvas, className }: { setup: string; canvas?: Ref<HTMLCanvasElement>; className?: string }) {
  const state = applyAlg(solved(3), upright(setup));
  const at = (axis: number, u: number, v: number, a: number, b: number) => {
    const point = [0, 0, 0];
    point[axis] = 1.5;
    point[u] = a;
    point[v] = b;
    return project(point);
  };
  return (
    <span aria-hidden="true" className={cn("relative block", className)}>
    <canvas ref={canvas} width="0" height="0" className="peer pointer-events-none absolute z-10" style={{ left: `${(-ROOM / 92) * 100}%`, top: `${(-ROOM / 99) * 100}%`, width: `${(1 + (2 * ROOM) / 92) * 100}%`, maxWidth: "none" }} />
    <svg viewBox="-46 -46 92 99" className="w-full peer-data-playing:invisible">
      {SIGHT.map(([face, axis, u, v]) => (
        <g key={face}>
          <path d={path(AROUND.map(([a, b]) => at(axis, u, v, a * 1.5, b * 1.5)), [0.04, 0.04, 0.04, 0.04])} fill="var(--cube-body)" stroke="var(--cube-body)" strokeWidth="1" strokeLinejoin="round" />
          {SLOTS.map((slot, i) => {
            if (slot.face !== face) return null;
            const a = slot.p[u]!, b = slot.p[v]!;
            // To the cube's edge on its outside, a hairline short of the next sticker elsewhere.
            const reach = (x: number, side: number) => x + side * (x === side ? 0.475 : 0.45);
            // The cube's own corner: sharp where the three faces meet, softer as fewer of them are in sight around it.
            const own = (i: number, j: number) => [0.13, 0.04, 0][Number(i > 0) + Number(j > 0)]!;
            const round = AROUND.map(([i, j]) => (a === i && b === j ? own(i, j) : a !== i && b !== j ? (a && b ? 0.13 : 0.27) : 0.04));
            return <path key={i} d={path(AROUND.map(([i, j]) => at(axis, u, v, reach(a, i), reach(b, j))), round)} fill={fill(state[i]!)} />;
          })}
        </g>
      ))}
    </svg>
    </span>
  );
}
