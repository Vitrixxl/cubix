/**
 * The app's timer on the landing page, to try, laid as it is there (native/ui/src/timer.rs): the time on the page's panel,
 * its averages, its verdict, and the last times as tabs beside it, over it where the window stands up; one pressed takes the
 * colour, and the panel tells of it. Held, the colour runs out and the time goes to the middle; nothing moves while the solve
 * runs, and all comes back with it. By a finger, the mouse, or the space bar once the pad has the focus.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { clsx as cn } from "cn/lite";
import type { Penalty } from "../../../src/shared/types";
import { tr } from "../../../src/client/i18n";
import { averageOf, best, effective, fmtSolve, fmtTime, toHundredths } from "../../../src/client/lib/format";
import { Fused, useSlot } from "./Fused";
import { useInView } from "./HeroCube";
import { Spot, burst, reduced } from "./moves";

interface Solve { id: number; ms: number; penalty: Penalty }
/** What the timer opens on, the oldest first: enough for each time told to have its average of twelve. */
const FIRST: Solve[] = [15240, 16080, 14920, 13400, 15870, 14110, 15420, 13880, 14760, 13020, 14480, 15110, 14230, 12990, 13760, 14230, 12640].map((ms, id) => ({ id, ms, penalty: "none" }));
/** How many of the last times have a tab. */
const TOLD = 5;
/** How long the pad is held before the timer is ready: the app's own. */
const HOLD = 300;
const VERDICTS: { penalty: Penalty; label: string }[] = [{ penalty: "none", label: "OK" }, { penalty: "+2", label: "+2" }, { penalty: "dnf", label: "DNF" }];
type Phase = "rest" | "hold" | "ready" | "run";

const written = (s: Solve) => fmtSolve(s.ms, s.penalty);
const worth = (s: Solve | undefined) => (s ? effective(s.ms, s.penalty) : null);
/** How far a time is from the one before it, as the app writes it. */
const change = (now: number | null, was: number | null) => {
  if (now === null || was === null) return "";
  const by = now - was;
  return `${by < 0 ? "−" : by ? "+" : "±"}${fmtTime(Math.abs(by))} s`;
};
/** What makes a text as wide as five figures' time: a longer one is smaller. */
const fit = (text: string) => Math.min(1, 4.5 / [...text].reduce((wide, c) => wide + (c === "." || c === ":" ? 0.45 : c < "A" ? 1 : 1.2), 0)).toFixed(3);

export function TimerDemo({ title, children }: { title: ReactNode; children: ReactNode }) {
  const part = useRef<HTMLElement>(null), box = useRef<HTMLDivElement>(null), from = useRef(0), frame = useRef(0);
  const slot = useSlot(box, TOLD), seen = useInView(box, "-20%");
  const [phase, setPhase] = useState<Phase>("rest"),
    [solves, setSolves] = useState(FIRST),
    [picked, pick] = useState<number | null>(null);
  const last = solves.length - 1, tabs = solves.slice(-TOLD).reverse(), at = picked === null ? 0 : tabs.findIndex((s) => s.id === picked), told = tabs[at]!;

  // The colour comes to the last time as the part is reached.
  useEffect(() => {
    if (box.current!.getBoundingClientRect().top > innerHeight && !reduced()) slot(TOLD - 1, TOLD - 1);
  }, []);
  useEffect(() => {
    if (seen) slot(at);
  }, [seen, at]);

  // The colour's edge and the digits, written as they change rather than drawn again by React sixty times a second.
  const edge = (share: number) => box.current?.style.setProperty("--edge", String(share));
  // In the text they already are: a new one would be lost to what draws the page.
  const digits = (text: string) => part.current?.querySelectorAll<HTMLElement>(".clock").forEach((node) => {
    node.firstChild!.nodeValue = text;
    node.style.setProperty("--fit", fit(text));
  });
  // The best of them all: a cube's stickers are thrown up from its tab, once it is there.
  useEffect(() => {
    const value = worth(solves[last]);
    if (last < FIRST.length || value === null || value > best(solves.map(worth))!) return;
    const wait = setTimeout(() => {
      const { x, y, width } = box.current!.querySelector(".fused-rides")!.getBoundingClientRect();
      burst(x + width / 2, y);
    }, 260);
    return () => clearTimeout(wait);
  }, [last]);
  useEffect(() => {
    if (phase !== "hold" && phase !== "run") return;
    const draw = () => {
      const gone = performance.now() - from.current;
      if (phase === "run") digits(fmtTime(toHundredths(gone)));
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
      const solve: Solve = { id: solves[last]!.id + 1, ms: toHundredths(performance.now() - from.current), penalty: "none" };
      setSolves([...solves, solve]);
      pick(null);
      // Out of sight, the colour is at the new one at once.
      slot(0, 0);
      digits(written(solve));
      go("rest");
    }
  };
  const release = () => {
    if (phase === "ready") go("run");
    else if (phase === "hold") cancel();
  };
  /** Let go too soon, or the page scrolled under the finger: back to the time told. */
  const cancel = () => {
    if (phase !== "hold" && phase !== "ready") return;
    digits(written(told));
    go("rest");
  };

  // Up to the time told, as they were then.
  const average = (of: number, back = at) => {
    const upTo = solves.slice(0, last - back + 1).map(worth);
    return fmtTime(upTo.length < of ? null : averageOf(upTo.slice(-of)));
  };
  const figures = [["Ao5", average(5)], ["Ao12", average(12)], ["Best", fmtTime(best(solves.map(worth)))]] as const;
  const averages = (className: string) => (
    <dl className={cn("grid grid-cols-3 gap-x-3", className)}>
      {figures.map(([name, value]) => (
        <div key={name} className="flex min-w-0 flex-col gap-0.5">
          <dt className="text-[0.8rem] leading-tight font-medium text-muted-foreground lg:text-sm">{tr(name)}</dt>
          <dd className="text-lg leading-tight font-semibold tracking-[-0.01em] lg:text-2xl">{value}</dd>
        </div>
      ))}
    </dl>
  );
  const hint = tr("Hold here, then let go"), since = change(worth(told), worth(solves[last - at - 1]));
  const said = phase === "hold" ? tr("Keep holding…") : phase === "ready" ? tr("Release to start") : phase === "run" ? tr("Press to stop") : hint;
  // Beside the panel, a tab says how far it is from the one before; over it, the panel does.
  const tells = phase === "rest" && since && (picked !== null || last >= FIRST.length) ? tr("{0} vs the last one", { 0: since }) : said;
  const text = phase === "rest" ? written(told) : "0.00", clock = { className: "clock font-semibold tracking-[-0.055em]", style: { "--fit": fit(text) } as React.CSSProperties };
  const still = phase === "rest", judged = VERDICTS.findIndex((v) => v.penalty === told.penalty);
  return (
    <section ref={part} id="timer" data-phase={phase} className="group relative scroll-mt-16 pt-16 pb-(--gutter) md:pt-20 lg:pt-[clamp(1.25rem,calc(100svh_-_46rem),2.5rem)]">
      <button
        type="button"
        aria-label={tr("Hold, then release to start")}
        className="peer absolute inset-0 z-20 cursor-pointer touch-pan-y outline-none! select-none [-webkit-tap-highlight-color:transparent]"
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
      <div className="fades grid gap-x-20 px-(--side) pb-9 md:pb-12 lg:grid-cols-2 lg:pb-11">
        <div className="flex flex-col gap-4">{title}</div>
        {children}
      </div>
      {/* Where the window stands up, the averages are on the ground, over the tabs. */}
      {averages("fades px-(--side) pb-9 md:pb-12 lg:hidden")}
      <Fused
        box={box}
        className="drains [--high:clamp(15rem,36svh,26rem)] [--big:min(calc((100vw_-_2*var(--side))/2.3),calc((var(--high)_-_62px_-_2*var(--pad))*1.2),17rem)] peer-focus-visible:[&_.held]:opacity-100 lg:[--high:clamp(19rem,calc(73svh_-_12rem),30rem)] lg:[--beside:calc(50%_-_var(--gap)/2)] lg:[--big:min(calc((50vw_-_3*var(--side))/2.35),calc(var(--high)*0.46))]"
        tabs={tabs.map((s, i) => ({
          id: s.id,
          at: i,
          fresh: s.id >= FIRST.length,
          face: (
            <>
              <span className="text-[0.95rem] font-semibold tracking-[-0.01em] sm:text-lg lg:pl-(--tab-side) lg:text-[1.6rem]">{written(s)}</span>
              <span className="hidden text-base font-medium opacity-80 lg:block">{change(worth(s), worth(solves[last - i - 1]))}</span>
              <span className="hidden items-baseline gap-2.5 pr-(--tab-side) text-lg font-semibold lg:flex">
                <span className="text-base font-medium opacity-70">Ao5</span>
                {average(5, i)}
              </span>
            </>
          ),
        }))}
        tab={(tab, props) => (
          <button key={tab.id} type="button" inert={!still} aria-pressed={tab.at === at} onClick={() => pick(tab.at ? (tab.id as number) : null)} {...props} className={cn(props.className, "z-30 cursor-pointer")} />
        )}
        under={
          <div aria-hidden="true">
            <span {...clock} className={cn(clock.className, "transition-colors group-data-[phase=hold]:text-destructive group-data-[phase=ready]:text-success group-data-[phase=run]:tabular-nums")}>{text}</span>
            <span className="absolute inset-x-(--pad) bottom-(--pad) text-center text-lg font-medium text-muted-foreground opacity-0 group-data-[phase=ready]:opacity-100 group-data-[phase=run]:opacity-100">{said}</span>
          </div>
        }
        over={
          <>
            <span {...clock} className={cn(clock.className, "group-data-[phase=run]:tabular-nums")}>{text}</span>
            <span className="held absolute border-3 border-(--deep) top-[calc(var(--out)+var(--gap)+6px)] right-[6px] bottom-[6px] left-[6px] rounded-[calc(var(--round)-6px)] opacity-0 lg:top-[6px] lg:right-[calc(var(--out)+var(--gap)+6px)]" />
          </>
        }
        rides={<Spot id="timer" className="fades bottom-full left-1/2 -translate-x-1/2 lg:right-(--round) lg:left-auto lg:translate-x-0" />}
      >
        <div className="flex h-full flex-col justify-end gap-5">
          {averages("hidden max-w-[34rem] lg:grid")}
          <div className="flex items-center justify-between gap-4">
            <span className="min-w-0 text-[0.95rem] leading-tight font-medium text-balance sm:text-lg lg:order-1 lg:text-right">
              <span className="lg:hidden">{tells}</span>
              <span className="hidden lg:block">{said}</span>
            </span>
            <div role="group" aria-label={tr("Penalty")} inert={!still} className="pointer-events-auto relative z-30 grid h-11 w-[10.25rem] shrink-0 grid-cols-3 rounded-full bg-(--on-colour-fill) p-1 md:w-60">
              {/* A new time's is there at once. */}
              <span key={last} aria-hidden="true" className="absolute inset-y-1 left-1 w-[calc((100%-0.5rem)/3)] rounded-full bg-primary transition-[translate] duration-500 ease-(--settle)" style={{ translate: `${judged * 100}% 0` }} />
              {VERDICTS.map(({ penalty, label }, i) => (
                <button key={penalty} type="button" aria-pressed={i === judged} onClick={() => setSolves(solves.map((s) => (s === told ? { ...s, penalty } : s)))} className={cn("relative cursor-pointer rounded-full text-[0.95rem] font-semibold transition-colors duration-200", i === judged ? "text-primary-foreground" : "hover:bg-(--on-colour-line)")}>{label}</button>
              ))}
            </div>
          </div>
        </div>
      </Fused>
    </section>
  );
}
