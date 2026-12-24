/**
 * What draws the page's cubes as they turn (the app's own `cubeShapes`), a chunk of its own: HeroCube.tsx fetches it as the
 * cube nears the window, Landing.tsx as a case is pointed at. Until then they are pictures.
 */
import { SLOTS, applyAlg, applyMove, invertAlg, parseAlg, solved } from "../../../src/shared/cube";
import { CUBE_BODY, cubeSceneDuration, cubeShapes, cubeViewRadius, type CubeOrientation, type CubeScene } from "../../../src/shared/cubeScene";
import { paintShapes } from "../paint";
import { ROOM, fill, upright } from "./CaseCube";
import { apartShapes } from "./pieces";
import { loopScene } from "./solve";

export { CUBE_PITCH, CUBE_YAW, cubeOrientation } from "../../../src/shared/cubeScene";
export const LOOP = loopScene();

/** Paints `scene` `moves` into it on a square canvas, as sharp as the screen, `scale` times its usual size, its pieces `apart`. */
export function paintScene(canvas: HTMLCanvasElement, scene: CubeScene, moves: number, orientation: CubeOrientation, scale: number, apart: number) {
  const side = canvas.clientWidth,
    ratio = Math.min(devicePixelRatio || 1, 2),
    pixels = Math.round(side * ratio);
  if (!side) return;
  if (canvas.width !== pixels) canvas.width = canvas.height = pixels;
  const ctx = canvas.getContext("2d")!;
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, pixels, pixels);
  ctx.setTransform(ratio * scale, 0, 0, ratio * scale, (pixels * (1 - scale)) / 2, (pixels * (1 - scale)) / 2);
  const seconds = (moves / scene.moves.length) * cubeSceneDuration(scene);
  paintShapes(ctx, apart > 0.002 ? apartShapes(scene, moves, orientation, apart) : cubeShapes(scene, seconds, undefined, undefined, orientation), side, cubeViewRadius(scene));
}

/** Plays a case's solution once on the canvas laid over its picture, holds it solved, then sets the case up again. */
export function solveCase(canvas: HTMLCanvasElement, setup: string) {
  if (canvas.dataset.playing || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  canvas.dataset.playing = "";
  const moves = parseAlg(invertAlg(upright(setup)));
  let state = applyAlg(solved(3), upright(setup));
  const states = [Array.from(state)];
  for (const move of moves) states.push(Array.from((state = applyMove(state, move))));
  // Each sticker by its number, painted in the page's own colours.
  const scene: CubeScene = { size: 3, colors: SLOTS.map((_, i) => i), states, moves };
  const ctx = canvas.getContext("2d")!, value = (colour: string) => {
    canvas.style.color = colour;
    return getComputedStyle(canvas).color;
  };
  const colours = SLOTS.map((_, i) => value(fill(i))), body = value("var(--cube-body)");
  const width = canvas.clientWidth, ratio = Math.min(devicePixelRatio || 1, 2), unit = (width * ratio) / (92 + 2 * ROOM);
  canvas.width = width * ratio;
  canvas.height = (99 + 2 * ROOM) * unit;
  const solve = moves.length * 130, rest = 700, back = moves.length * 45, born = performance.now();
  const draw = (now: number) => {
    const t = now - born, at = t < solve ? t / solve : t < solve + rest ? 1 : Math.max(0, 1 - (t - solve - rest) / back);
    // Solved, it jumps.
    const jump = t > solve && t < solve + rest * 0.7 ? Math.sin((Math.PI * (t - solve)) / (rest * 0.7)) * 7 : 0;
    ctx.clearRect(0, 0, canvas.width, canvas.height);
    for (const { points, color, line } of cubeShapes(scene, at * cubeSceneDuration(scene))) {
      ctx.beginPath();
      for (const [x, y] of points) ctx.lineTo((46 + ROOM + x! * 20) * unit, (46 + ROOM - y! * 20 - jump) * unit);
      if (line) {
        ctx.strokeStyle = body;
        ctx.lineWidth = unit;
        ctx.stroke();
      } else {
        ctx.fillStyle = color === CUBE_BODY ? body : colours[color]!;
        ctx.fill();
      }
    }
    if (t < solve + rest + back) return void requestAnimationFrame(draw);
    delete canvas.dataset.playing;
    canvas.width = 0;
  };
  requestAnimationFrame(draw);
}
