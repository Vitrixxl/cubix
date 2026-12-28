/**
 * The app's timer on the landing page, to try: the last solves as a curve, the time on the page's colour, the five last
 * times under it. Held, the colour
 * runs out; it stays away while the solve runs, nothing moving behind the time, and comes back with it
 * (native/ui/src/timer.rs). By a finger, the mouse, or the space bar once the pad has the focus.
 * The part comes in full of colour, which goes down to where it rests, the solves riding on it, as the page scrolls.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { clsx as cn } from "cn/lite";
import { tr } from "../../../src/client/i18n";
import { under } from "./curve";
import { Spot, burst, clamp, put, useScrub } from "./moves";

/** What the timer opens on, in milliseconds. */
const FIRST = [15240, 14920, 13400, 15870, 14110, 13020, 14480, 13760, 14230, 12640];
/** How far across the window the last solve is, in hundredths. */
const LAST = 94;
/** How long the pad is held before the timer is ready: the app's own. */
const HOLD = 300;
const written = (ms: number) => {
  const s = Math.floor(ms / 10) / 100, minutes = Math.floor(s / 60);
  return minutes ? `${minutes}:${(s - minutes * 60).toFixed(2).padStart(5, "0")}` : s.toFixed(2);
};
type Phase = "rest" | "hold" | "ready" | "run";

/** What lies on the colour, drawn twice: in the ground's ink, and under the colour's edge in the one that reads on it. */
function Face({ digits, said, times, hidden, children }: { digits: string; said: string; times: number[]; hidden?: boolean; children?: ReactNode }) {
  return (
    <div aria-hidden={hidden} className="absolute inset-x-0 bottom-0 flex h-(--rest) flex-col justify-between gap-6 px-(--side) pt-6 pb-8 md:flex-row md:items-start md:gap-16 md:pt-8">
      <div className="flex shrink-0 flex-col gap-3 md:gap-5">
        <span data-digits className="group-data-[phase=run]:tabular-nums text-[clamp(6.5rem,19vw,17rem)] leading-[0.76] font-semibold tracking-[-0.055em] whitespace-nowrap">{digits}</span>
        <span className="text-lg font-medium text-muted-foreground md:text-xl">{said}</span>
        <span className="flex gap-1.5 md:gap-2">
          {times.slice(-5).map((ms, i) => <span key={i} className={cn("flex h-10 min-w-14 items-center justify-center rounded-full bg-secondary px-2 text-sm font-semibold sm:text-base md:h-11 md:min-w-20", i < 4 && "text-muted-foreground")}>{written(ms)}</span>)}
        </span>
      </div>
      {children}
    </div>
  );
}

export function TimerDemo({ title, children }: { title: ReactNode; children: ReactNode }) {
  const pad = useRef<HTMLDivElement>(null), from = useRef(0), frame = useRef(0);
  const [phase, setPhase] = useState<Phase>("rest"),
    [times, setTimes] = useState(FIRST),
    [mine, setMine] = useState(0);
  const last = times.at(-1)!;

  // The colour's edge and the digits, written as they change rather than drawn again by React sixty times a second.
  const edge = (share: number) => pad.current?.style.setProperty("--edge", String(share));
  // In the text they already are: a new one would be lost to what draws the page.
  const digits = (text: string) => pad.current?.querySelectorAll("[data-digits]").forEach((node) => (node.firstChild!.nodeValue = text));
  // How much of the part above it the colour still fills.
  useScrub(pad, ({ top }) => {
    const full = 1 - clamp((innerHeight - top) / (innerHeight * 0.85));
    pad.current!.querySelectorAll<HTMLElement>("[data-level]").forEach((node) => put(node, "--full", full.toFixed(4)));
    pad.current!.toggleAttribute("data-coming", full > 0);
  });
  // The best of them all: thrown up from its place on the curve once it is there.
  const newest = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!mine || last > Math.min(...times)) return;
    const wait = setTimeout(() => {
      const { x, y, width } = newest.current!.getBoundingClientRect();
      burst(x + width / 2, y);
    }, 260);
    return () => clearTimeout(wait);
  }, [mine]);
  useEffect(() => {
    if (phase !== "hold" && phase !== "run") return;
    const draw = () => {
      const gone = performance.now() - from.current;
      if (phase === "run") digits(written(gone));
      else {
        edge(Math.max(0, 1 - gone / HOLD));
        if (gone >= HOLD) return setPhase("ready");
      }
      frame.current = requestAnimationFrame(draw);
    };
    draw();
    return () => cancelAnimationFrame(frame.current);
  }, [phase]);

  const go = (next: Phase) => {
    // No frame of the phase before writes over what this one shows.
    cancelAnimationFrame(frame.current);
    from.current = performance.now();
    if (next === "rest") edge(1);
    setPhase(next);
  };
  const press = () => {
    if (phase === "rest") {
      digits("0.00");
      go("hold");
    } else if (phase === "run") {
      const ms = performance.now() - from.current;
      setTimes((list) => [...list.slice(1), ms]);
      setMine((n) => n + 1);
      digits(written(ms));
      go("rest");
    }
  };
  const release = () => {
    if (phase === "ready") go("run");
    else if (phase === "hold") cancel();
  };
  /** Let go too soon, or the page scrolled under the finger: back to the last time. */
  const cancel = () => {
    if (phase !== "hold" && phase !== "ready") return;
    digits(written(last));
    go("rest");
  };

  // As the app says it: how far this time is from the one before, both as they are written.
  const by = Math.floor(last / 10) - Math.floor(times.at(-2)! / 10), change = `${by < 0 ? "−" : by ? "+" : "±"}${written(Math.abs(by) * 10)} s`;
  const said = phase === "hold" ? tr("Keep holding…") : phase === "ready" ? tr("Release to start") : phase === "run" ? tr("Press to stop") : mine ? tr("{0} vs the last one", { 0: change }) : tr("Hold here, then let go");
  const shown = phase === "rest" ? written(last) : undefined;
  // How they compare: a fifth between the fastest and the slowest fills the room, less keeps them close.
  const low = Math.min(...times), high = Math.max(Math.max(...times), low * 1.2);
  const face = { digits: shown ?? "0.00", said, times }, share = (ms: number) => 0.12 + 0.8 * ((ms - low) / (high - low));
  // From side to side of the window, the last one a little before its end, where the ball stands.
  const curve = under(times.map((ms, i) => [(i * LAST) / (times.length - 1), 100 - 100 * share(ms)]), 100, 100);
  return (
    <section id="timer" className="scroll-mt-16">
      <div ref={pad} data-phase={phase} className="group relative overflow-hidden pb-[calc(var(--rest)+var(--bars))] [--bars:12rem] [--edge:1] [--rest:16rem] md:[--bars:clamp(10rem,22svh,15rem)] md:[--rest:20rem] lg:[--rest:clamp(20rem,42svh,27rem)]">
        <div className="flex flex-col gap-4 px-(--side) pt-16 pb-8 transition-opacity duration-300 group-data-[phase=ready]:opacity-30 group-data-[phase=run]:opacity-0 md:pt-20">{title}</div>
        {/* The solves, the colour's own edge: they sink with it, and rise again with the new one. */}
        <div aria-hidden="true" data-level className="absolute inset-x-0 bottom-[calc(var(--rest)*var(--edge)_+_(100%_-_var(--rest))*var(--full)_-_2px)] h-(--bars) group-data-coming:duration-0! transition-[bottom,opacity] duration-500 ease-(--settle) group-data-[phase=hold]:duration-0 group-data-[phase=ready]:opacity-0 group-data-[phase=ready]:duration-150 group-data-[phase=run]:opacity-0 group-data-[phase=run]:duration-0">
          <svg viewBox="0 0 100 100" preserveAspectRatio="none" className="swell absolute inset-0 size-full"><path style={{ d: `path("${curve}")` } as React.CSSProperties} d={curve} /></svg>
          <span ref={newest} data-give className="absolute transition-[bottom] duration-500 ease-(--settle)" style={{ left: `${LAST}%`, bottom: `${100 * share(last)}%` }}><Spot id="timer" className="bottom-0 left-1/2 -translate-x-1/2" /></span>
        </div>
        <Face {...face} />
        <div data-level className="on-colour absolute inset-x-0 bottom-0 h-[calc(var(--rest)*var(--edge)_+_(100%_-_var(--rest))*var(--full))] overflow-hidden group-data-coming:duration-0! transition-[height] duration-500 ease-(--settle) group-data-[phase=hold]:duration-0 group-data-[phase=run]:duration-0">
          <Face {...face} hidden>{children}</Face>
        </div>
        <button
          type="button"
          aria-label={tr("Hold, then release to start")}
          className="absolute inset-0 z-20 cursor-pointer touch-pan-y -outline-offset-4! select-none [-webkit-tap-highlight-color:transparent]"
          onPointerDown={(e) => {
            if (e.button) return;
            e.currentTarget.setPointerCapture(e.pointerId);
            press();
          }}
          onPointerUp={release}
          onPointerCancel={cancel}
          onContextMenu={(e) => e.preventDefault()}
          onBlur={cancel}
          onKeyDown={(e) => {
            if (e.key !== " " && !(phase === "run" && e.key !== "Tab")) return;
            e.preventDefault();
            if (!e.repeat) press();
          }}
          onKeyUp={(e) => {
            if (e.key === " ") release();
          }}
        />
      </div>
    </section>
  );
}
