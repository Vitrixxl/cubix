/**
 * The app's timer on the landing page, to try: the last solves as capsules, the last of them one with the colour that the
 * time is on, its figures in pebbles beside it. Held, the colour
 * runs out; it stays away while the solve runs, nothing moving behind the time, and comes back with it
 * (native/ui/src/timer.rs). By a finger, the mouse, or the space bar once the pad has the focus.
 * The part comes in full of colour, which goes down to where it rests, the solves riding on it, as the page scrolls.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { clsx as cn } from "cn/lite";
import { tr } from "../../../src/client/i18n";
import { Spot, burst, clamp, put, useScrub } from "./moves";

/** What the timer opens on, in milliseconds. */
const FIRST = [15210, 14920, 13850, 14920, 13400, 15870, 14110, 13020, 14480, 13170, 13990, 12640];
/** How many of them stand on the colour. */
const BARS = 9;
/** Random-state scrambles, as the app writes them: another one comes with each solve. */
const SCRAMBLES = ["D' F' U2 F R L2 F' L' B2 U' B' R2 U F2 D2 R2 D' R2 D R2", "U' F B D R' L' F R' B R D2 B' U2 F R2 B' D2 F2 U2 F U2", "F2 D F' L' F' U B U' R U' F2 L2 F2 U D B2 U R2 U", "R B2 R' D2 R' D2 U2 B2 L R2 U2 F' D F U' L2 D2 R' D' F2"];
/** How long the pad is held before the timer is ready: the app's own. */
const HOLD = 300;
const written = (ms: number) => {
  const s = Math.floor(ms / 10) / 100, minutes = Math.floor(s / 60);
  return minutes ? `${minutes}:${(s - minutes * 60).toFixed(2).padStart(5, "0")}` : s.toFixed(2);
};
type Phase = "rest" | "hold" | "ready" | "run";
/** An average as the WCA counts it: without the best nor the worst. */
const average = (list: number[]) => [...list].sort((a, b) => a - b).slice(1, -1).reduce((sum, ms) => sum + ms, 0) / (list.length - 2);

/** Figures in pebbles, as the app has them. */
export const Figures = ({ of, className }: { of: { name: string; value: string }[]; className?: string }) => (
  <dl className={cn("grid gap-1.5 md:gap-2.5", className)}>
    {of.map(({ name, value }) => (
      <div key={name} className="pebble flex flex-col justify-center gap-0.5 px-5 py-3.5 max-sm:items-center max-sm:px-2 md:px-8 md:py-6">
        <dt className="text-sm font-medium text-muted-foreground md:text-base">{name}</dt>
        <dd className="text-xl leading-none font-semibold tracking-[-0.03em] md:text-4xl">{value}</dd>
      </div>
    ))}
  </dl>
);

/** What lies on the colour, drawn twice: in the ground's ink, and under the colour's edge in the one that reads on it. */
function Face({ digits, said, hidden, children }: { digits: string; said: string; hidden?: boolean; children?: ReactNode }) {
  return (
    <div aria-hidden={hidden} className="absolute inset-x-0 bottom-0 flex h-(--rest) flex-col justify-between gap-6 px-(--side) pt-7 pb-6 lg:flex-row lg:items-start lg:gap-16 lg:pt-12">
      <div className="flex shrink-0 flex-col gap-3 md:gap-5">
        <span data-digits className="group-data-[phase=run]:tabular-nums text-[clamp(6.5rem,19vw,17rem)] leading-[0.76] font-semibold tracking-[-0.055em] whitespace-nowrap">{digits}</span>
        <span className="text-lg font-medium text-muted-foreground md:text-xl">{said}</span>
      </div>
      {children}
    </div>
  );
}

export function TimerDemo({ title }: { title: ReactNode }) {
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
  // The best of them all: thrown up from its bar once it stands.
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
  const bars = times.slice(-BARS), low = Math.min(...bars), high = Math.max(Math.max(...bars), low * 1.2);
  const figures = [{ name: "Ao5", value: written(average(times.slice(-5))) }, { name: "Ao12", value: written(average(times)) }, { name: tr("Best"), value: written(Math.min(...times)) }, { name: tr("Solves"), value: String(times.length + mine) }];
  const face = { digits: shown ?? "0.00", said };
  return (
    <section id="timer" className="scroll-mt-16">
      <div ref={pad} data-phase={phase} className="group relative overflow-hidden pb-[calc(var(--rest)+var(--bars))] [--bars:12rem] [--edge:1] [--rest:20rem] md:[--bars:clamp(10rem,22svh,15rem)] md:[--rest:20rem] lg:[--rest:clamp(20rem,42svh,27rem)]">
        <div className="flex flex-col gap-4 px-(--side) pt-16 pb-8 transition-opacity duration-300 group-data-[phase=ready]:opacity-30 group-data-[phase=run]:opacity-0 md:pt-20">
          {/* Said as the colour that fills the part leaves it. */}
          <div data-level className="flex flex-col gap-4 [opacity:calc(1_-_1.8*var(--full))]">{title}</div>
          <p aria-hidden="true" data-level className="max-w-[60rem] [opacity:calc(1_-_3*var(--full))] pt-4 text-lg leading-relaxed font-medium [word-spacing:0.35em] md:pt-8 md:text-2xl">{SCRAMBLES[mine % SCRAMBLES.length]}</p>
        </div>
        {/* The solves, standing on the colour's edge: they sink with it, and rise again with the new one. */}
        <div aria-hidden="true" data-level className="absolute inset-x-0 bottom-[calc(var(--rest)*var(--edge)_+_(100%_-_var(--rest))*var(--full)_-_2px)] flex h-(--bars) items-end gap-1.5 pl-(--side) group-data-coming:duration-0! transition-[bottom,opacity] duration-500 ease-(--settle) group-data-[phase=hold]:opacity-60 group-data-[phase=hold]:duration-0 group-data-[phase=ready]:opacity-0 group-data-[phase=ready]:duration-150 group-data-[phase=run]:opacity-0 group-data-[phase=run]:duration-0">
          {bars.map((ms, i) => {
            const now = i === BARS - 1, share = 0.34 + 0.66 * ((ms - low) / (high - low));
            const shade = 1 + Math.floor((i * 5) / (BARS - 1));
            return (
              <span key={`${mine}-${i}`} ref={now ? newest : undefined} data-give={now || undefined} className={cn("relative flex-1 text-center text-sm font-semibold transition-[height] duration-500 sm:text-lg", now ? "joins ml-3 rounded-t-[min(4.5vw,3.5rem)] pt-5 max-sm:rounded-t-[2rem]" : "mb-2.5 rounded-full pt-6 md:mb-4 md:pt-8", now && mine > 0 && "grows", i < BARS - 5 && "max-sm:hidden")} style={now ? { height: `${share * 100}%`, background: "var(--colour)", color: "var(--on)" } : { height: `${share * 100}%`, background: `var(--stair-${shade})`, color: `var(--on-stair-${shade})` }}>
                {written(ms)}
                {now && <Spot id="timer" className="bottom-full left-1/2 -translate-x-1/2" />}
              </span>
            );
          })}
        </div>
        <Face {...face}><Figures of={figures} className="transition-opacity duration-300 group-data-[phase=ready]:opacity-30 group-data-[phase=run]:opacity-0 grid-cols-4 max-sm:grid-cols-3 max-sm:[&>:last-child]:hidden lg:w-[34rem] lg:grid-cols-2" /></Face>
        <div data-level className="on-colour absolute inset-x-0 bottom-0 rounded-tl-(--round) h-[calc(var(--rest)*var(--edge)_+_(100%_-_var(--rest))*var(--full))] overflow-hidden group-data-coming:duration-0! transition-[height] duration-500 ease-(--settle) group-data-[phase=hold]:duration-0 group-data-[phase=run]:duration-0">
          <Face {...face} hidden><Figures of={figures} className="transition-opacity duration-300 group-data-[phase=ready]:opacity-30 group-data-[phase=run]:opacity-0 grid-cols-4 max-sm:grid-cols-3 max-sm:[&>:last-child]:hidden lg:w-[34rem] lg:grid-cols-2" /></Face>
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
