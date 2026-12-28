/**
 * The landing page at the site's root, in the native app's own look: two flat colours, a deep ground and the one that
 * stands on it, across the whole window; no card, no outline (html.landing in globals.css). Its title is its first
 * picture, the times from a first solve to a next record along a curve; its timer is the app's, to try; and it wears any of
 * the app's mixes of colours (mixes.ts). A ball goes down it with its reader (moves.tsx). It offers the app to download (native/package.sh builds it into the site's
 * download/ at each deployment) and shows it by its own screenshots (desktop/assets/landing).
 * The build renders it to HTML (desktop/web.ts), so search engines and language models read it whole without JavaScript.
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { ArrowUpRight, Check, Coffee, Download, Monitor, Smartphone, type LucideIcon } from "lucide-react";
import { clsx as cn } from "cn/lite";
import { Logo } from "../logo";
import { FAQ, FEATURES, IMPORTS, NAME, SOURCE, type Feature } from "./content";
import { CaseCube } from "./CaseCube";
import { HeroCube, useInView } from "./HeroCube";
import { Ball, Letters, Spot, burst, call, clamp, put, reduced, useMoves, useScrub } from "./moves";
import { LanguagePicker } from "./LanguagePicker";
import { TimerDemo } from "./TimerDemo";
import { MIXES, slice, theme, type Mix } from "./mixes";
import { under } from "./curve";
import { EVENTS } from "../../../src/shared/puzzles";
import { useLanguage } from "../language";
import { language, locale, preferred, said, setLanguage, tr } from "../../../src/client/i18n";
import { localePath } from "../../../src/client/lib/route";

const COFFEE = "https://buymeacoffee.com/vitrixxl";
/** The Android app (native/package.sh), built into the site's download/ at each deployment: a phone's, half the weight, unless the device says it has another processor. */
function useApk() {
  const [apk, setApk] = useState("/download/qbix-arm64.apk");
  useEffect(() => { if (/Android|CrOS/.test(navigator.userAgent) && /x86/.test(navigator.userAgent + navigator.platform)) setApk("/download/qbix.apk"); }, []);
  return apk;
}
/** The desktop app is built where it runs: one line clones the code and runs native/install.sh. */
const LINUX = "git clone --depth 1 https://github.com/Vitrixxl/cubix && cubix/native/install.sh";
/** The study « Répéter ou mélanger » (in French), copied into the site by desktop/web.ts, and the survey behind it. */
const STUDY = { pdf: "/repeter-ou-melanger.pdf", survey: "/enquete" };
const SHOT = "/assets/landing/";

/** A part's title, as large as the page's words go under the first one. */
const TITLE = "max-w-[14ch] text-[clamp(2.4rem,5.6vw,5rem)] leading-[1] font-semibold tracking-[-0.04em] text-balance";
const TEXT = "max-w-[52ch] text-lg leading-relaxed text-muted-foreground text-pretty";
/** A part's room around what it says. */
const PART = "px-(--side) py-20 md:py-32";
const HUGE = "max-w-[12ch] text-[clamp(2.9rem,7.4vw,7.6rem)] leading-[0.95] font-semibold tracking-[-0.05em]";
const LINK = "rounded-sm underline decoration-1 underline-offset-4 hover:decoration-2";

const feature = (id: string) => FEATURES.find((f) => f.id === id) as Feature;

/** A part's title, its letters standing up once in sight. */
const Title = ({ children, className = TITLE, end }: { children: string; className?: string; end?: ReactNode }) => (
  <h2 data-enter aria-label={children} className={className}><Letters end={end}>{children}</Letters></h2>
);

/** A part whose top edge is a slope as it comes in, level once it is there (globals.css, `.rising`). */
function Rising({ children, className, ...rest }: React.ComponentProps<"section">) {
  const part = useRef<HTMLElement>(null);
  useScrub(part, ({ top }) => {
    // Level by a quarter of the window from its top, or where the page ends short of it.
    const left = document.documentElement.scrollHeight - innerHeight - scrollY, way = Math.min(innerHeight * 0.75, innerHeight - top + left);
    put(part.current!, "--rise", (1 - clamp((innerHeight - top) / way)).toFixed(4));
  });
  return <section ref={part} className={cn("rising", className)} {...rest}>{children}</section>;
}

/** The app's mark: its 3×3 grid, one sticker in the colour. */
function Mark({ size = 22 }: { size?: number }) {
  return (
    <span aria-hidden="true" className="grid shrink-0 grid-cols-3" style={{ width: size, height: size, gap: size * 0.1 }}>
      {Array.from({ length: 9 }, (_, i) => <span key={i} className={cn("rounded-[25%]", i === 2 ? "bg-(--colour)" : "bg-foreground")} />)}
    </span>
  );
}

function Action({ href, download, main, icon: Icon, children }: { href: string; download?: boolean; main?: boolean; icon: LucideIcon; children: ReactNode }) {
  return (
    <a href={href} download={download ? "" : undefined} className={cn(main ? "btn-main" : "btn", "inline-flex min-h-14 items-center justify-center gap-2.5 rounded-2xl px-6 text-base font-semibold")}>
      <Icon className="size-5" aria-hidden="true" />
      {children}
    </a>
  );
}
/** The two ways to get the app, wherever the page offers it. */
const Get = () => (
  <div className="flex flex-wrap gap-3 max-sm:flex-col">
    <Action main download href={useApk()} icon={Smartphone}>{tr("Download for Android")}</Action>
    <Action href="#linux" icon={Monitor}>{tr("Install on Linux")}</Action>
  </div>
);

/** What a feature lets one do, then the few things to know of it. */
const Points = ({ of, className }: { of: Feature; className?: string }) => (
  <ul className={cn("flex flex-col text-base leading-snug", className)}>
    {of.points.slice(0, 3).map((point) => <li key={point} className="border-t border-border py-3.5 text-pretty">{said(point)}</li>)}
  </ul>
);

/** The way the title tells: a cuber's times, each at what they learned; the last one is still to come. */
const CLIMB = [
  { time: "2:41", label: "First solve", high: 20 },
  { time: "1:08", label: "Beginner method", high: 29 },
  { time: "38.20", label: "F2L", high: 40 },
  { time: "24.65", label: "PLL", high: 55 },
  { time: "17.92", label: "OLL", high: 71 },
  { time: "", label: "Next PB", high: 86 },
];
/** Level over what is written of each, a slope from one to the next. */
const WAY = under(CLIMB.flatMap(({ high }, i) => [-4.6, 4.6].map((side) => [((i + 0.5) * 100) / 6 + side, 100 - high] as const)), 100, 100);
/** When the ball lands on each as the page opens, in seconds, and when it lies still on the last. */
const LANDS = CLIMB.map((_, i) => 0.6 + i * 0.25), STILL = LANDS.at(-1)! + 0.7;
/** The ball's way up the curve, one bounce on each: across on one element, up and down on the other, in shares of the
 * curve's own size. Written in the page, so it plays before any script has come. */
const OPENING = (() => {
  const when = (t: number) => `${((t / STILL) * 100).toFixed(2)}%`, last = LANDS.length - 1;
  const across = LANDS.map((t, i) => `${when(t)}{translate:${((i + 0.5) * 100) / 6}cqw}`).join("");
  const up = LANDS.map((t, i) => {
    const { high } = CLIMB[i]!, next = CLIMB[i + 1]?.high ?? high;
    const over = i < last ? Math.max(high, next) + 13 : high + 5;
    return `${when(t)}{translate:0 -${high}cqh;scale:1.3 0.7;animation-timing-function:cubic-bezier(0.2,0.6,0.5,1)}${when(t + (i < last ? 0.125 : 0.2))}{translate:0 -${over}cqh;scale:1;animation-timing-function:cubic-bezier(0.5,0,0.8,0.4)}`;
  }).join("");
  return `@keyframes climb-across{0%,${when(0.2)}{translate:-6cqw}${across}100%{translate:${(5.5 * 100) / 6}cqw}}@keyframes climb-up{0%,${when(0.2)}{translate:0 -70cqh;scale:0.9 1.1;animation-timing-function:cubic-bezier(0.5,0,0.8,0.4)}${up}100%{translate:0 -${CLIMB[last]!.high}cqh;scale:1}}`;
})();
function Climb() {
  const opened = useRef(0);
  useEffect(() => void (opened.current = performance.now() + STILL * 1000), []);
  return (
    <div aria-hidden="true" className="climb pointer-events-none relative flex h-full items-end">
      <style>{OPENING}</style>
      <div className="tide absolute inset-0">
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" className="absolute inset-0 size-full"><path d={WAY} /></svg>
      </div>
      {CLIMB.map(({ time, label, high }, i) => {
        const last = i === CLIMB.length - 1;
        const step = (
          <div
            key={label}
            data-give
            className={cn("stair pointer-events-auto text-(--deep)", last ? "stair-last absolute right-0 bottom-0" : "relative flex-1")}
            style={{ height: last ? undefined : `${high}%`, "--i": i, "--lands": `${LANDS[i]}s`, "--high": `${high}%` } as React.CSSProperties}
            // The ball goes to the time pointed at, once the page has opened.
            onPointerEnter={(e) => e.pointerType === "mouse" && performance.now() > opened.current && call(`climb-${i}`)}
            onPointerLeave={() => call(null)}
          >
            <Spot id={`climb-${i}`} from={last ? 1 : 0} className={cn("bottom-full left-1/2 -translate-x-1/2", last && "home")} />
            <div className="stair-words flex flex-col items-center gap-0.5 px-1 pt-3 text-center md:pt-5">
              {time && <span className="text-[clamp(0.95rem,2.5vw,2.4rem)] leading-tight font-semibold tracking-[-0.03em]">{time}</span>}
              <span className={cn("text-balance", last ? "stair-next leading-tight font-semibold tracking-[-0.03em]" : "text-[clamp(0.66rem,1.1vw,1rem)] font-medium opacity-85")}>{tr(label)}</span>
            </div>
          </div>
        );
        return last ? [<span key="room" className="flex-1" />, step] : step;
      })}
      <span className="climber absolute bottom-0 left-0" style={{ "--still": `${STILL}s` } as React.CSSProperties}><span className="block size-7 -translate-x-1/2 rounded-full bg-foreground md:size-10" /></span>
    </div>
  );
}
/** The page's top, held in the window while its colour rises over it all: what comes next is on it. */
function Opening({ children }: { children: ReactNode }) {
  const track = useRef<HTMLElement>(null), pin = useRef<HTMLDivElement>(null);
  useScrub(track, (box) => {
    const held = pin.current!, last = held.querySelector<HTMLElement>(".climb")!, top = Math.min(64, innerHeight - held.offsetHeight), way = box.height - held.offsetHeight;
    held.style.top = `${top}px`;
    put(last, "--under", `${64 - top}px`);
    put(last, "--p", (way > 1 ? clamp((top - box.top) / way / 0.9) : 0).toFixed(4));
    put(last, "--over", `${last.parentElement!.offsetTop}px`);
  });
  return (
    <section ref={track} className="opening">
      <div ref={pin} className="sticky top-16 flex min-h-[calc(100svh-4rem)] flex-col">
        <div className="relative flex flex-1 flex-col justify-between gap-10 pt-8 md:min-h-[29rem] md:pt-10">
          <h1 aria-label={tr("From your first solve to your next PB.")} className="mx-(--side) max-w-[11ch] text-[clamp(2.9rem,min(7.4vw,11.6svh),7.6rem)] leading-[0.95] font-semibold tracking-[-0.05em]"><Letters>{tr("From your first solve to your next PB.")}</Letters></h1>
          <div className="max-md:h-[21rem] md:absolute md:inset-x-0 md:top-0 md:-bottom-px">
            <Climb />
          </div>
        </div>
        {children}
      </div>
    </section>
  );
}

/** The mixes, each a disc of its two colours; the one worn is ringed. `large`, the ball stands on it, and `onLook` hears
 * of the one pointed at. */
type Wear = (mix: Mix, from: Element) => void;
function Mixes({ mix, onMix, large, onLook }: { mix: Mix; onMix: Wear; large?: boolean; onLook?: (mix: Mix | null) => void }) {
  return (
    <div role="group" aria-label={tr("Colours")} data-enter={large || undefined} className={large ? "grid w-full grid-cols-3 gap-3 sm:grid-cols-6 lg:grid-cols-12" : "grid grid-cols-6 justify-items-center gap-1.5 max-sm:w-full lg:grid-cols-12"}>
      {MIXES.map((m, i) => {
        const on = m.id === mix.id;
        return (
          <div key={m.id} data-give className={cn("relative", large && "pops")} style={{ "--i": i } as React.CSSProperties}>
            <button type="button" aria-pressed={on} aria-label={tr(m.name)} title={tr(m.name)} onClick={(e) => onMix(m, e.currentTarget)} onPointerEnter={(e) => e.pointerType === "mouse" && onLook?.(m)} onPointerLeave={() => onLook?.(null)} className={cn("cursor-pointer transition-transform duration-200 ease-(--settle) active:scale-95", large ? "flex w-full flex-col overflow-hidden rounded-2xl text-center ring-offset-3 hover:-translate-y-1.5" : "block size-9 rounded-full p-1 hover:scale-120", on ? "ring-2 ring-foreground" : "hover:ring-2 hover:ring-border")}>
              {large ? (
                <>
                  <span className="block h-14" style={{ background: m.deep }} />
                  <span className="py-2.5 text-sm font-semibold" style={{ background: m.colour, color: m.deep }}>{tr(m.name)}</span>
                </>
              ) : <span className="block size-full rounded-full" style={{ background: `linear-gradient(${m.deep} 50%, ${m.colour} 50%)` }} />}
            </button>
            {large && on && <Spot id={`mix-${m.id}`} ink="text-(--on-shade-3)" className="bottom-full left-1/2 -translate-x-1/2" />}
          </div>
        );
      })}
    </div>
  );
}

/** The app's own screens in all its mixes at once, a slice each, or whole in the one to `show`. Each picture lies over the
 * one before from its slice's left edge on, so that they part without a gap. Only the slices are fetched: a mix's whole
 * picture is once it is looked at, its ground standing for it meanwhile. */
const SCREENS = [
  { name: "desk", alt: "Qbix on a computer: the F2L cases", width: 2160, height: 1350, className: "min-w-0 flex-1 rounded-t-3xl max-sm:hidden" },
  { name: "phone", alt: "Qbix on a phone: the timer", width: 588, height: 1266, className: "w-[24%] max-w-72 rounded-t-3xl max-sm:mx-auto max-sm:w-3/4 md:rounded-t-[2rem]" },
];
function Screens({ mix, show }: { mix: Mix; show: Mix | null }) {
  const box = useRef<HTMLDivElement>(null), seen = useInView(box), [parted, setParted] = useState(false);
  useEffect(() => {
    if (seen && !reduced()) setParted(true);
  }, [seen]);
  const whole = MIXES.indexOf(show ?? mix), looked = useRef(new Set([0]));
  if (show) looked.current.add(whole);
  return (
    <div ref={box} className="flex items-end gap-4 px-(--side) pt-14 md:gap-10 md:pt-20">
      {SCREENS.map(({ name, alt, width, height, className }) => (
        <div key={name} className={cn("relative overflow-hidden", className)}>
          {MIXES.map((m, i) => {
            const from = parted && !show ? (i / MIXES.length) * 100 : i <= whole ? 0 : 100;
            // Cut on a slant, as the duel's edge.
            const cut = from === 0 ? "0% 0, 100% 0, 100% 100%, 0% 100%" : `${from + 3}% 0, 101% 0, 101% 100%, ${from - 3 + (from === 100 ? 4 : 0)}% 100%`;
            const { left, right } = slice(i, width), part = [left, right].map((x) => `${(x / width) * 100}%`);
            // Its ground beside its slice, not under it: the cut's edge would show it through, as a dark line.
            const ground = i > 0 ? `linear-gradient(90deg, ${m.deep} ${part[0]}, transparent 0 ${part[1]}, ${m.deep} 0)` : undefined;
            return (
              <div key={m.id} className={cn("transition-[clip-path] duration-700 ease-(--settle)", i > 0 && "absolute inset-0")} style={{ background: ground, clipPath: `polygon(${cut})`, transitionDelay: parted && !show ? `${i * 35}ms` : "0ms" }}>
                {i > 0 && <img src={`${SHOT}${name}-${m.id}-slice.avif`} alt="" loading="lazy" decoding="async" className="absolute inset-y-0 h-full max-w-none" style={{ left: part[0], width: `calc(${((right - left) / width) * 100}% + 1px)` }} />}
                {looked.current.has(i) && <img src={`${SHOT}${name}-${m.id}.avif`} alt={i === whole ? tr(alt) : ""} width={width} height={height} loading="lazy" decoding="async" className="relative block h-auto w-full" />}
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}

/** Two groups of the first two layers' cases, as the app lists them: a band as full as the group is learned. */
const GROUPS = [
  { name: "Free Pairs", cases: { 1: "R U R' U'", 2: "R' F R F'", 3: "F' U F", 4: "R U' R'" }, learned: [1, 3, 4] },
  { name: "Disconnected Pairs", cases: { 5: "R U R' U2 R U' R' U", 6: "r U' R' U' R U r' U", 7: "R U2 R' U R U2 R' U", 8: "r' U' R2 U' R2 U2 r", 9: "F' U F U' R U R' U", 10: "R U' R' U' R U' R' U", 19: "R U R' U' R U2 R' U'", 20: "R' U' R U R' U2 R U y" }, learned: [5, 6, 7, 9, 10] },
];
function Cases() {
  const [learned, setLearned] = useState(() => new Set(GROUPS.flatMap((g) => g.learned)));
  const toggle = (id: number) => setLearned((set) => {
    const next = new Set(set);
    if (!next.delete(id)) next.add(id);
    return next;
  });
  return GROUPS.map(({ name, cases }, g) => {
    const list = Object.entries(cases).map(([id, setup]) => ({ id: Number(id), setup })), count = list.filter((c) => learned.has(c.id)).length, full = `${(count / list.length) * 100}%`;
    const words = (
      <span className="flex h-14 items-center justify-between gap-4 px-(--side) text-lg font-semibold">
        <span>{tr(name)}</span>
        <span>{tr("{0} of {1} learned", { 0: count, 1: list.length })}</span>
      </span>
    );
    return (
      <div key={name} data-enter>
        <div data-give className="relative" style={{ background: "var(--shade-3)", color: "var(--on-shade-3)" }}>
          {words}
          <div aria-hidden="true" className="fills absolute inset-0 bg-(--colour) text-(--deep) transition-[clip-path] duration-700 ease-(--settle)" style={{ clipPath: `inset(0 calc(100% - var(--share)) 0 0)`, "--share": full } as React.CSSProperties}>{words}</div>
          {/* The ball stands where the first band's colour ends, pushed on as cases are learned. */}
          {g === 0 && <span aria-hidden="true" className="absolute bottom-full transition-[left] duration-700 ease-(--settle)" style={{ left: full }}><Spot id="cases" className="right-0 bottom-0" /></span>}
        </div>
        <ul className="grid grid-cols-4 gap-x-2 gap-y-5 px-(--side) pt-7 pb-10 sm:grid-cols-6 lg:grid-cols-8">
          {list.map(({ id, setup }, i) => {
            const known = learned.has(id), solve = (e: React.SyntheticEvent) => {
              const canvas = e.currentTarget.querySelector("canvas")!;
              void import("./player").then(({ solveCase }) => solveCase(canvas, setup));
            };
            return (
              <li key={id} className="pops" style={{ "--i": i } as React.CSSProperties}>
                {/* Pointed at or pressed, the case is solved. */}
                <button type="button" aria-pressed={known} aria-label={`F2L ${id}, ${tr(known ? "Learned" : "New")}`} onPointerEnter={(e) => e.pointerType === "mouse" && solve(e)} onClick={(e) => { toggle(id); solve(e); }} className="group flex w-full cursor-pointer flex-col items-center gap-2 rounded-2xl">
                  <CaseCube setup={setup} className="w-full max-w-36 transition-transform duration-200 group-active:scale-95" />
                  <span key={String(known)} className={cn("min-w-10 rounded-full px-3 py-0.5 text-center text-base font-semibold", known ? "bg-(--colour) text-(--deep)" : "text-muted-foreground")}>{id}</span>
                </button>
              </li>
            );
          })}
        </ul>
      </div>
    );
  });
}

/** A day's training as the app shows it: each part a band, the next one in the colour, each after it a shade less. */
const DAY = [
  { name: "Learn new cases", what: "Two new cases a day" },
  { name: "Recognition", what: "Name the case before the time runs out" },
  { name: "Average", what: "Full solves, apart from the timer's" },
  { name: "Cross + 1", what: "Plan the cross and a first pair" },
];
/** The bands fill the window and the scroll goes through the day: the part it is at takes the room and the colour, those
 * behind are done (globals.css, `.day`). At rest, the day's list with its first part next. */
function Training() {
  const track = useRef<HTMLDivElement>(null), [part, setPart] = useState(0);
  useScrub(track, (box) => {
    const way = box.height - track.current!.firstElementChild!.clientHeight;
    if (way > 1) setPart(Math.floor(clamp((64 - box.top) / way, 0, 0.999) * DAY.length));
  });
  return (
    <div ref={track} className="day">
      <ol>
        {DAY.map(({ name, what }, i) => {
          const now = i === part, done = i < part, shade = i - part;
          return (
            <li key={name} data-now={now || undefined} data-give className="relative flex flex-col justify-center overflow-hidden px-(--side) py-8" style={now ? { background: "var(--colour)", color: "var(--deep)" } : done ? { background: "var(--stair-1)", color: "var(--on-stair-1)" } : { background: `var(--shade-${shade})`, color: `var(--on-shade-${shade})` }}>
              <span className={cn("day-name flex items-center gap-[0.35em] text-balance font-semibold tracking-[-0.04em]", now ? "text-[clamp(2.6rem,8.4vw,8.4rem)]" : "text-[clamp(1.35rem,2.4vw,2.2rem)]", "leading-none")}>
                {tr(name)}
                {done && <Check className="stands size-[1em] shrink-0" strokeWidth={3} aria-hidden="true" />}
              </span>
              <span className="day-what"><span className="block overflow-hidden text-xl font-medium md:text-3xl"><span className="block pt-3 md:pt-6">{tr(what)}</span></span></span>
              {now && <Spot id={`day-${i}`} from={1} ink="text-(--deep)" className="right-(--side) bottom-0" />}
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** A duel as the app keeps its score: two sides, one's own on the colour, which gains ground as one leads. */
const DUEL = { mine: ["11.92", "12.18", "12.05", "11.35"], theirs: ["12.44", "11.70", "12.92", "13.05"] };
function Duel() {
  const won = DUEL.mine.map((time, i) => Number(time) < Number(DUEL.theirs[i]));
  // Played solve after solve once in sight; whole for whoever has no script, or asked for less motion.
  const box = useRef<HTMLDivElement>(null), seen = useInView(box), [round, setRound] = useState(won.length);
  useEffect(() => {
    if (!reduced()) setRound(0);
  }, []);
  useEffect(() => {
    if (!seen || round >= won.length || reduced()) return;
    const next = setTimeout(() => setRound(round + 1), round ? 1000 : 600);
    return () => clearTimeout(next);
  }, [seen, round]);
  const score = (mine: boolean) => won.slice(0, round).filter((w) => w === mine).length, share = 50 + 8 * (score(true) - score(false));
  const side = (name: string, times: string[], mine: boolean) => (
    <div className="flex flex-col gap-4 md:gap-6">
      <span className="text-lg font-semibold md:text-xl">{name}</span>
      <span key={score(mine)} className="stands text-[clamp(7rem,19vw,17rem)] leading-[0.76] font-semibold tracking-[-0.05em]">{score(mine)}</span>
      <ul className="flex flex-col gap-1 pt-2 text-xl font-semibold md:text-2xl">
        {times.map((time, i) => <li key={`${time}-${i < round}`} className={cn("origin-bottom-left", i < round ? "stands" : "invisible", won[i] !== mine && "text-muted-foreground opacity-70")}>{time}</li>)}
      </ul>
    </div>
  );
  return (
    <div ref={box} data-give aria-hidden="true" className="relative grid transition-[grid-template-columns] duration-700 ease-(--settle)" style={{ gridTemplateColumns: `${share}fr ${100 - share}fr` }}>
      <div className="on-colour relative px-(--side) py-10 md:py-16 md:[clip-path:polygon(0_0,100%_0,calc(100%-5rem)_100%,0_100%)]">{side(tr("You"), DUEL.mine, true)}</div>
      <div className="px-6 py-10 md:py-16">{side("alex_cubes", DUEL.theirs, false)}</div>
      {/* The ball stands on the edge between the two, and goes where it is pushed. */}
      <span className="absolute bottom-full transition-[left] duration-700 ease-(--settle)" style={{ left: `${share}%` }}><Spot id="duel" className="right-0 bottom-0" /></span>
    </div>
  );
}

/** A year of practice, a disc a month as large as it has solves. */
const YEAR = [310, 240, 520, 380, 460, 690, 350, 210, 620, 540, 940, 780];
function Year() {
  const month = new Intl.DateTimeFormat(locale(), { month: "short" }), most = Math.max(...YEAR);
  return (
    <ul data-enter className="grid grid-cols-4 items-center gap-3 px-(--side) md:grid-cols-6 xl:grid-cols-12" aria-hidden="true">
      {YEAR.map((n, i) => (
        <li key={i} className="flex aspect-square items-center justify-center">
          {/* As much colour as solves: the disc's area, not its width. */}
          <span data-give className="relative" style={{ width: `${Math.sqrt(n / most) * 100}%`, aspectRatio: 1 }}>
            <span className="drops flex size-full items-center justify-center rounded-full bg-(--colour) text-sm font-semibold text-(--deep) md:text-base" style={{ "--i": i } as React.CSSProperties}>{month.format(new Date(2026, i, 15))}</span>
            {i === YEAR.length - 1 && <Spot id="year" from={0.65} className="bottom-full left-1/2 -translate-x-1/2" />}
          </span>
        </li>
      ))}
    </ul>
  );
}

/** A thing to know, in a column of them. */
const Thing = ({ id, title, children }: { id: string; title: string; children: ReactNode }) => (
  <div id={id} className="flex scroll-mt-24 flex-col gap-3 border-t border-border pt-6 pb-12">
    <h3 className="text-2xl leading-tight font-semibold tracking-[-0.02em] text-balance">{title}</h3>
    <div className="flex max-w-[52ch] flex-col gap-4 text-lg leading-relaxed text-muted-foreground text-pretty">{children}</div>
  </div>
);

export function Landing() {
  // The root arrives in English for every visitor; once React has taken it over, it takes the device's language. A
  // page of its own language (/fr/…) keeps it: that is the page a search engine shows for it.
  useLanguage();
  useEffect(() => {
    if (location.pathname !== "/") return;
    const chosen = preferred();
    if (chosen !== "en") void setLanguage(chosen, false);
  }, []);
  // The page opens on the first mix, which its stylesheet knows by night and by day; another is worn from here.
  const [mix, setMix] = useState(MIXES[0]!), [worn, setWorn] = useState(false);
  const [looked, look] = useState<Mix | null>(null);
  /** The page changes colours from where its new ones were chosen, in a disc that grows over it all (globals.css). */
  const wear: Wear = (next, from) => {
    if (next === mix && worn) return;
    const change = () => flushSync(() => {
      setMix(next);
      setWorn(true);
    });
    if (reduced() || !("startViewTransition" in document)) return change();
    const { x, y, width, height } = from.getBoundingClientRect(), root = document.documentElement, at = [x + width / 2, y + height / 2] as const;
    root.style.setProperty("--from", `${at[0]}px ${at[1]}px`);
    root.style.setProperty("--reach", `${Math.hypot(Math.max(at[0], innerWidth - at[0]), Math.max(at[1], innerHeight - at[1]))}px`);
    root.classList.add("wearing");
    void document.startViewTransition(change).finished.finally(() => root.classList.remove("wearing"));
  };
  useMoves();
  const apk = useApk();
  useEffect(() => {
    if (!worn) return;
    const day = matchMedia("(prefers-color-scheme: light)");
    const dress = () => {
      const colours = theme(mix, !day.matches);
      for (const [name, value] of Object.entries(colours)) document.documentElement.style.setProperty(`--${name}`, value);
      document.querySelector('meta[name="theme-color"]')?.setAttribute("content", colours.background!);
    };
    dress();
    day.addEventListener("change", dress);
    return () => day.removeEventListener("change", dress);
  }, [mix, worn]);

  const nav = "rounded-lg px-3 py-2 text-base font-medium text-muted-foreground transition-colors hover:text-foreground";
  const [timer, algorithms, training, learn, duel, stats, challenges] = ["timer", "algorithms", "training", "learn", "duel", "stats", "challenges"].map(feature) as [Feature, Feature, Feature, Feature, Feature, Feature, Feature];
  return (
    <div className="flex min-h-svh flex-col overflow-x-clip text-foreground [--side:clamp(1.25rem,4.2vw,5rem)]">
      <header className="sticky top-0 z-40 w-full bg-background transition-colors duration-300">
        <div className="flex h-16 items-center gap-3 px-(--side) md:gap-6">
          <a href={localePath(language(), "/")} className="flex items-center gap-2.5 rounded-xl" aria-label={tr("{0} home", { 0: NAME })}>
            <Mark />
            <span className="text-xl font-semibold tracking-[-0.03em]">{NAME}</span>
          </a>
          <nav aria-label={tr("Sections")} className="flex items-center max-md:hidden">
            <a href="#timer" className={nav}>{tr("What it does")}</a>
            <a href="#colours" className={nav}>{tr("Colours")}</a>
            <a href="#faq" className={nav}>{tr("Questions")}</a>
          </nav>
          <span className="flex-1" />
          <LanguagePicker className="h-10 max-sm:hidden" />
          <a href="#download" className="btn-main inline-flex h-10 items-center rounded-xl px-4 text-base font-semibold">{tr("Download")}</a>
        </div>
      </header>

      <main>
        {/* The title over its curve, the edge of the colour the app is offered from. */}
        <Opening>
          <div className="on-colour flex flex-wrap items-end justify-between gap-x-10 gap-y-6 px-(--side) pt-6 pb-8 md:pt-7 md:pb-9">
            <p className="w-full text-xl leading-snug font-medium text-pretty xl:text-2xl xl:tracking-[-0.01em]">{tr("The free speedcubing app: time your solves, learn the algorithms, drill what you learned.")}</p>
            <div className="flex flex-wrap items-center gap-x-6 gap-y-4 max-sm:w-full max-sm:flex-col max-sm:items-stretch">
              <Get />
              <p className="text-base font-medium text-muted-foreground lg:max-[84rem]:hidden">{tr("No account needed, works offline")}</p>
            </div>
            <Mixes mix={mix} onMix={wear} />
          </div>
        </Opening>

        <TimerDemo title={<><Title>{said(timer.hook)}</Title><p className={TEXT}>{said(timer.summary)}</p></>}>
          <Points of={timer} className="ml-auto min-w-0 flex-1 max-w-[34rem] max-lg:hidden" />
        </TimerDemo>

        <section id="algorithms" className="scroll-mt-16 pt-20 md:pt-32">
          <div className="grid gap-x-20 gap-y-12 px-(--side) pb-20 lg:grid-cols-2 lg:items-center md:pb-28">
            <div className="flex flex-col gap-6">
              <Title>{said(algorithms.hook)}</Title>
              <p className={TEXT}>{said(algorithms.summary)}</p>
              <Points of={algorithms} className="mt-4 max-w-[34rem]" />
            </div>
            <HeroCube />
          </div>
          <Cases />
        </section>

        <section id="training" className="scroll-mt-16 pt-20 md:pt-28">
          <div className="flex flex-col gap-6 px-(--side) pb-14 md:pb-20">
            <Title>{said(training.hook)}</Title>
            <p className={TEXT}>{said(training.summary)}</p>
          </div>
          <Training />
        </section>

        <section id="duel" className="scroll-mt-16 pt-20 md:pt-32">
          <div className="flex flex-col gap-6 px-(--side) pb-14 md:pb-20">
            <Title>{said(duel.hook)}</Title>
            <p className={TEXT}>{said(duel.summary)}</p>
          </div>
          <Duel />
        </section>

        <section id="stats" className="flex scroll-mt-16 flex-col gap-14 pt-20 pb-24 md:gap-20 md:py-32">
          <div className="grid gap-x-20 gap-y-8 px-(--side) lg:grid-cols-2">
            <div className="flex flex-col gap-6">
              <Title>{said(stats.hook)}</Title>
              <p className={TEXT}>{said(stats.summary)}</p>
            </div>
            <Points of={stats} className="max-w-[34rem] self-end" />
          </div>
          <Year />
        </section>

        {/* The app itself, in the mix the page wears. */}
        <Rising id="colours" className="scroll-mt-16 pt-20 md:pt-28" style={{ background: "var(--shade-3)", color: "var(--on-shade-3)" }}>
          <div className="flex flex-col gap-6 px-(--side)">
            <Title>{tr("Twelve pairs of colours. Pick yours.")}</Title>
            <p className={TEXT}>{tr("The whole app wears it, by night and by day. So does this page.")}</p>
            <div className="pt-10"><Mixes large mix={mix} onMix={wear} onLook={look} /></div>
          </div>
          <Screens mix={mix} show={looked ?? (worn ? mix : null)} />
        </Rising>

        <section id="more" className={cn(PART, "flex scroll-mt-16 flex-col gap-14 pb-10 md:gap-20 md:pb-20")}>
          <Title>{tr("And everything around it")}</Title>
          <div className="grid gap-x-20 md:grid-cols-2">
            <Thing id={learn.id} title={said(learn.hook)}><p>{said(learn.summary)}</p></Thing>
            <Thing id={challenges.id} title={said(challenges.hook)}><p>{said(challenges.summary)}</p></Thing>
            <Thing id="puzzles" title={tr("Every WCA event")}>
              <ul data-enter aria-label={tr("Puzzles")} className="flex flex-wrap gap-x-5 gap-y-4 pt-1">
                {EVENTS.map((e, i) => <li key={e.id} className="pops" style={{ "--i": i } as React.CSSProperties} title={said(e.label)} aria-label={said(e.label)}><Logo size={30} puzzle={e.id} /></li>)}
              </ul>
            </Thing>
            <Thing id="import" title={tr("Switch from your timer in a minute")}>
              <p>{tr("Export your times from your current timer and drop the file in Qbix, with their dates, penalties, scrambles and sessions.")}</p>
              <ul aria-label={tr("Timers you can import from")} className="flex flex-wrap gap-x-5 gap-y-1 text-base font-medium text-foreground">
                {IMPORTS.map((name) => <li key={name}>{said(name)}</li>)}
              </ul>
            </Thing>
            <Thing id="free" title={tr("Free. Really.")}><p>{tr("No ads, ever. No premium tier: every feature for everyone, from the first solve to competition. No subscription, no trial.")}</p></Thing>
            <Thing id="source" title={tr("Open source")}>
              <p>{said(NAME)} {tr("is an independent project, and its code is public.")}{" "}<a href={SOURCE} className={cn(LINK, "font-medium text-foreground")}>{tr("Read it on GitHub")}</a></p>
            </Thing>
          </div>
        </section>

        <Rising id="download" className="on-colour scroll-mt-16">
          <div className={cn(PART, "flex flex-col gap-14 md:gap-20")}>
            <div className="flex flex-col gap-6">
              <Title>{tr("Take Qbix with you")}</Title>
              <p className={TEXT}>{tr("The app, drawn by your graphics card: the timer, the algorithms and the training, even without a connection.")}</p>
            </div>
            <div className="grid gap-x-20 md:grid-cols-2">
              <Thing id="android" title={tr("Android")}>
                <p>{tr("Open the file on your phone and allow installing from your browser when Android asks.")}</p>
                <div><Action main download href={apk} icon={Download}>{tr("Download for Android")}</Action></div>
              </Thing>
              <Thing id="linux" title={tr("Linux")}>
                <p>{tr("Qbix is built on your computer: this line fetches its code, builds it (Rust is needed) and adds Qbix to your applications.")}</p>
                <code className="rounded-2xl bg-(--deep) px-5 py-4 font-mono text-sm leading-relaxed break-all text-(--colour) select-all">{LINUX}</code>
              </Thing>
              <Thing id="study" title={tr("Study: repeat or mix?")}>
                <p>{tr("Which way of practising makes algorithms stick: drilling one case at a time, or mixing them? Our research report (in French), with the data of its survey.")}</p>
                <p className="flex flex-wrap gap-x-6 gap-y-2 font-semibold text-foreground">
                  <a href={STUDY.pdf} download className={LINK}>{tr("Download the study (PDF)")}</a>
                  <a href={STUDY.survey} className={LINK}>{tr("The survey")}</a>
                </p>
              </Thing>
              <Thing id="others" title={tr("Windows, macOS and iPhone")}><p>{tr("They are on their way.")}</p></Thing>
            </div>
          </div>
        </Rising>

        <section id="faq" className={cn(PART, "flex scroll-mt-16 flex-col gap-14 md:gap-20")}>
          <Title>{tr("Questions")}</Title>
          <dl className="grid gap-x-20 md:grid-cols-2">
            {FAQ.map((item) => (
              <div key={item.question} className="flex flex-col gap-2 border-t border-border pt-5 pb-10">
                <dt className="text-xl leading-snug font-semibold tracking-[-0.015em] text-balance">{said(item.question)}</dt>
                <dd className="max-w-[58ch] text-lg leading-relaxed text-muted-foreground text-pretty">{said(item.answer)}</dd>
              </div>
            ))}
          </dl>
        </section>

        <Rising className="on-colour flex flex-col items-start gap-10 px-(--side) py-20 md:py-28">
          <Title className={HUGE} end={<Spot id="end" size="relative ml-[0.22em] inline-block size-[0.46em]" onLand={(spot) => { const { x, y, width } = spot.getBoundingClientRect(); burst(x + width / 2, y); }} />}>{tr("Ready for your next PB?")}</Title>
          <Get />
        </Rising>
      </main>

      <footer className="flex flex-wrap items-center gap-x-6 gap-y-3 px-(--side) py-10 text-base text-muted-foreground [&_a]:rounded-sm [&_a]:hover:text-foreground">
        <span className="flex items-center gap-2.5 text-foreground">
          <Mark size={20} />
          <span className="text-lg font-semibold tracking-[-0.03em]">{NAME}</span>
        </span>
        <span className="flex-1" />
        <a href={COFFEE} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1.5 font-medium text-foreground"><Coffee className="size-4" aria-hidden="true" />{tr("Buy me a coffee")}</a>
        <a href={SOURCE} className="inline-flex items-center gap-1">{tr("Source code")}<ArrowUpRight className="size-4" aria-hidden="true" /></a>
        <a href="/llms.txt">{tr("llms.txt")}</a>
        <a href="/legal">{tr("Legal notice")}</a>
        <a href="/privacy">{tr("Privacy policy")}</a>
        <a href="/terms">{tr("Terms of use")}</a>
        <a href="/privacy#cookies">{tr("Cookies")}</a>
        <LanguagePicker className="h-9 sm:hidden" />
        <span className="w-full text-sm">{tr("Not affiliated with Rubik's Brand Ltd or the World Cube Association.")}</span>
      </footer>
      <Ball />
    </div>
  );
}
