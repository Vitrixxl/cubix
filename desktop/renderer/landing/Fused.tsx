/**
 * The page's colour as the app lays it (native/ui/src/block.rs, shape.rs): a panel on the ground, one with a tab of what it
 * tells, the other tabs beside it, or over it where the window stands up. What is left between two of them is as wide
 * everywhere: where the tab goes out of the panel, the hollow is as round as the tab beside it and that room (globals.css,
 * `.fused`). The colour goes from a tab to another by a spring, over what is written of each, which is so drawn twice: in
 * the ground's ink, and on the colour in the one that reads there.
 */
import { useCallback, useEffect, useRef, type ReactNode, type RefObject } from "react";
import { clsx as cn } from "cn/lite";
import { clamp, reduced } from "./moves";

/** A tab: its place from the panel's own, the first; `low`, its place on a phone, or none there. */
export interface FusedTab { id: string | number; at: number; low?: number | null; face: ReactNode; fresh?: boolean }

/** The app's own spring (native/ui/src/spring.rs, `smooth`). */
const STIFF = 210, DAMP = 2 * 0.88 * Math.sqrt(STIFF);
/** Sends the colour to the tab at `to`, from `from` where it is given: sent elsewhere halfway, it goes on from where it is, as
 * fast as it was going. */
export function useSlot(box: RefObject<HTMLElement | null>, of: number) {
  const now = useRef({ at: 0, speed: 0, frame: 0 });
  useEffect(() => () => cancelAnimationFrame(now.current.frame), []);
  return useCallback((to: number, from?: number) => {
    const s = now.current;
    if (from !== undefined || reduced()) Object.assign(s, { at: from ?? to, speed: 0 });
    cancelAnimationFrame(s.frame);
    let last = performance.now();
    const draw = (time: number) => {
      for (let left = clamp((time - last) / 1000, 0, 0.05); left > 0; left -= 1 / 240) {
        const dt = Math.min(left, 1 / 240);
        s.speed += (STIFF * (to - s.at) - DAMP * s.speed) * dt;
        s.at += s.speed * dt;
      }
      last = time;
      const there = Math.abs(to - s.at) < 0.001 && Math.abs(s.speed) < 0.02;
      if (there) Object.assign(s, { at: to, speed: 0 });
      else s.frame = requestAnimationFrame(draw);
      box.current?.style.setProperty("--slot", clamp(s.at, 0, of - 1).toFixed(4));
    };
    draw(last);
  }, [box, of]);
}

const place = ({ at, low = at }: FusedTab) => ({ "--at": at, "--at-low": low ?? at }) as React.CSSProperties;
const FACE = "flex items-center justify-center lg:justify-between";

/** `under` lies on the ground, below the colour; `over`, on the colour, over the whole of it; `rides`, on the colour's tab. */
export function Fused({ box, tabs, tab, className, under, over, rides, children }: {
  box: RefObject<HTMLDivElement | null>;
  tabs: FusedTab[];
  /** Draws a tab's own element around its face: a button, where it is one. */
  tab: (tab: FusedTab, props: { className: string; style: React.CSSProperties; children: ReactNode }) => ReactNode;
  className?: string;
  under?: ReactNode;
  over?: ReactNode;
  rides?: ReactNode;
  children?: ReactNode;
}) {
  const gone = ({ low }: FusedTab) => low === null && "hidden md:flex";
  return (
    <div ref={box} className={cn("fused", className)} style={{ "--of": tabs.length, "--of-low": tabs.filter((t) => t.low !== null).length } as React.CSSProperties}>
      {under}
      <div className="fused-tabs">
        {tabs.map((t) => tab(t, { className: cn("fused-tab", FACE, t.fresh && "fused-fresh", gone(t)), style: { ...place(t), "--tone": `var(--tab-${t.at + 1})`, color: `var(--on-tab-${t.at + 1})` } as React.CSSProperties, children: t.face }))}
      </div>
      <div className="fused-colour">
        <div aria-hidden="true" className="fused-out">
          <div className="fused-told">
            <div>{tabs.map((t) => <div key={t.id} className={cn("fused-word", FACE, t.fresh && "fused-fresh", gone(t))} style={place(t)}>{t.face}</div>)}</div>
          </div>
        </div>
        <div className="fused-body">{children}</div>
        {over}
      </div>
      {rides && <div className="fused-rides">{rides}</div>}
    </div>
  );
}
