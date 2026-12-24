/** The landing page's cube as a picture: the build writes it to a file (desktop/web.ts), shown until the canvas plays. */
import { hexOf } from "../../../src/shared/cubeAppearance";
import { cubeShapes, cubeViewRadius } from "../../../src/shared/cubeScene";
import { solveScene } from "./solve";

export function CubeStill() {
  const scene = solveScene(), radius = cubeViewRadius(scene);
  return (
    <svg viewBox={`${-radius} ${-radius} ${radius * 2} ${radius * 2}`} xmlns="http://www.w3.org/2000/svg">
      {cubeShapes(scene, 0).map(({ points, color, line }, i) => (
        <polygon
          key={i}
          points={points.map((v) => `${v[0]!.toFixed(2)},${(-v[1]!).toFixed(2)}`).join(" ")}
          fill={line ? "none" : hexOf(color)}
          stroke={line ? hexOf(color) : undefined}
          strokeWidth={line ? 1 : undefined}
          vectorEffect="non-scaling-stroke"
        />
      ))}
    </svg>
  );
}
