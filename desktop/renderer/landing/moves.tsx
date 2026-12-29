/**
 * What moves on the landing page. One ball, the next record, goes down it with its reader: each part has a spot where it
 * lands (`Spot`), on a step, a bar or a band that gives under it. Blocks stand up from the ground they are on, a title's
 * letters too (`Letters`), once in sight (`useMoves`); what follows the scroll is drawn from where its part is in the
 * window (`useScrub`). Whoever asked for less motion gets the page at rest, and without its script it is whole: the
 * waiting is html.moves', set here (globals.css).
 */
import { Fragment, useEffect, useRef, useSyncExternalStore, type ReactNode, type RefObject } from "react";
import { clsx as cn } from "cn/lite";
import { STICKER } from "./CaseCube";

export const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
export const clamp = (v: number, low = 0, high = 1) => Math.min(high, Math.max(low, v));

/** Each `[data-enter]` waits out of sight, and plays once it comes in: `data-in`. */
export function useMoves() {
  useEffect(() => {
    if (reduced()) return;
    const sight = new IntersectionObserver((entries) => {
      for (const { isIntersecting, target } of entries) {
        if (!isIntersecting) continue;
        target.setAttribute("data-in", "");
        sight.unobserve(target);
      }
    }, { rootMargin: "0px 0px -15% 0px" });
    document.querySelectorAll("[data-enter]").forEach((node) => sight.observe(node));
    document.documentElement.classList.add("moves");
    return () => sight.disconnect();
  }, []);
}

/** Sets a style's variable, only as it changes: each time costs what is under the element its style. */
export const put = (node: HTMLElement, name: string, value: string) => {
  if (node.style.getPropertyValue(name) !== value) node.style.setProperty(name, value);
};

/** Calls `draw` with where `ref` is in the window, each time the page scrolls or changes size. */
export function useScrub(ref: RefObject<Element | null>, draw: (box: DOMRect) => void) {
  const latest = useRef(draw);
  latest.current = draw;
  useEffect(() => {
    if (reduced()) return;
    let frame = 0;
    const wake = () => (frame ||= requestAnimationFrame(() => {
      frame = 0;
      latest.current(ref.current!.getBoundingClientRect());
    }));
    wake();
    addEventListener("scroll", wake, { passive: true });
    addEventListener("resize", wake);
    return () => {
      cancelAnimationFrame(frame);
      removeEventListener("scroll", wake);
      removeEventListener("resize", wake);
    };
  }, [ref]);
}

/** A title's letters, each a block that stands up in its turn; `end` stays with the last word. Named by what holds them. */
export function Letters({ children, end }: { children: string; end?: ReactNode }) {
  let i = 0;
  const words = children.split(" ");
  return (
    <span aria-hidden="true">
      {words.map((word, w) => (
        <Fragment key={w}>
          {w > 0 && " "}
          <span className="inline-block whitespace-nowrap">
            {[...word].map((letter, l) => <span key={l} className="letter" style={{ "--i": i++ } as React.CSSProperties}>{letter}</span>)}
            {w === words.length - 1 && end}
          </span>
        </Fragment>
      ))}
    </span>
  );
}

/** Where the page opens: the ball is written there in its HTML. */
const HOME = "climb-5";
/** The spot the ball is on (none while it flies), and the one it was called to. */
let at = HOME, called: string | null = null;
const watching = new Set<() => void>();
const watch = (tell: () => void) => {
  watching.add(tell);
  return () => void watching.delete(tell);
};
const settle = (id: string) => {
  at = id;
  watching.forEach((tell) => tell());
};
let look = () => {};
/** Calls the ball to a spot; `null` gives it back to the scroll. */
export const call = (id: string | null) => {
  called = id;
  look();
};

/** A place the ball lands on, which its nearest `[data-give]` gives under. The scroll leads there once it
 * is `from` that share of the window up, or never at 0. */
export function Spot({ id, from = 0.8, size = "absolute size-7 md:size-10", ink = "text-foreground", className, onLand }: { id: string; from?: number; size?: string; ink?: string; className?: string; onLand?: (spot: HTMLElement) => void }) {
  const on = useSyncExternalStore(watch, () => at === id, () => id === HOME), spot = useRef<HTMLSpanElement>(null);
  useEffect(() => look(), [id]);
  useEffect(() => {
    if (on && "ball" in document.documentElement.dataset) onLand?.(spot.current!);
  }, [on]);
  return (
    <span ref={spot} aria-hidden="true" data-spot={id} data-from={from || undefined} className={cn("pointer-events-none", size, ink, className)}>
      {on && <span className="ball" />}
    </span>
  );
}

/** The ball in flight: thrown from the spot it was on to the next, wherever the page has gone meanwhile. */
export function Ball() {
  const dot = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (reduced()) return;
    const ball = dot.current!, root = document.documentElement;
    let frame = 0, flying = false, last = { x: innerWidth / 2, y: 0, size: 40 };
    const find = (id: string) => document.querySelector<HTMLElement>(`[data-spot="${id}"]`);
    const place = (node: Element) => {
      const { x, y, width, height } = node.getBoundingClientRect();
      return { x: x + width / 2, y: y + height / 2, size: width };
    };
    const throwTo = (id: string) => {
      const left = find(at), from = left ? place(left) : { ...last, y: last.y - scrollY }, scrolled = scrollY, born = performance.now();
      // From out of sight, it comes in by the window's nearest edge.
      from.y = clamp(from.y, -60, innerHeight + 60);
      flying = true;
      root.dataset.ball = "";
      settle("");
      ball.hidden = false;
      let lasts = 0, before = from.y;
      const draw = (now: number) => {
        const target = find(id);
        if (!target) {
          flying = false;
          ball.hidden = true;
          return look();
        }
        const to = place(target), start = from.y + scrolled - scrollY, top = Math.min(start, to.y) - clamp(Math.abs(to.x - from.x) * 0.25, 50, 170);
        const rise = Math.sqrt(start - top), fall = Math.sqrt(to.y - top);
        lasts ||= clamp(240 + 20 * (rise + fall), 480, 1000);
        const k = clamp((now - born) / lasts), turn = rise / (rise + fall);
        const y = k < turn ? top + (start - top) * (1 - k / turn) ** 2 : top + (to.y - top) * ((k - turn) / (1 - turn)) ** 2;
        const pull = clamp(Math.abs(y - before) / 90, 0, 0.28), size = (from.size + (to.size - from.size) * k) / 40;
        before = y;
        ball.style.background = getComputedStyle(target).color;
        ball.style.transform = `translate(${from.x + (to.x - from.x) * k - 20}px, ${y - 20}px) scale(${size * (1 - pull)}, ${size * (1 + pull)})`;
        if (k < 1) return void (frame = requestAnimationFrame(draw));
        flying = false;
        ball.hidden = true;
        settle(id);
        target.closest("[data-give]")?.animate({ translate: ["0 0", "0 0.7rem", "0 -0.2rem", "0 0"] }, { duration: 420, easing: "ease-out" });
        look();
      };
      frame = requestAnimationFrame(draw);
    };
    let waiting = 0;
    look = () => void (waiting ||= requestAnimationFrame(() => {
      waiting = 0;
      if (flying) return;
      const here = find(at);
      if (here) last = { ...place(here), y: place(here).y + scrollY };
      const next = called ?? [...document.querySelectorAll<HTMLElement>("[data-from]")].findLast((spot) => spot.getBoundingClientRect().top < innerHeight * Number(spot.dataset.from))?.dataset.spot;
      if (next && next !== at) throwTo(next);
    }));
    look();
    addEventListener("scroll", look, { passive: true });
    addEventListener("resize", look);
    return () => {
      cancelAnimationFrame(frame);
      cancelAnimationFrame(waiting);
      removeEventListener("scroll", look);
      removeEventListener("resize", look);
      look = () => {};
    };
  }, []);
  return <span ref={dot} hidden aria-hidden="true" className="pointer-events-none fixed top-0 left-0 z-30 size-10 rounded-full" />;
}

/** A cube's stickers thrown up from a point of the window: a record. */
export function burst(x: number, y: number) {
  if (reduced()) return;
  // Kept in the window: what flies past its side would widen a phone's page.
  const colours = Object.values(STICKER), sky = document.createElement("div");
  sky.className = "pointer-events-none fixed inset-0 z-50 overflow-hidden";
  document.body.append(sky);
  for (let i = 0; i < 42; i++) {
    const bit = document.createElement("span"), angle = (Math.random() - 0.5) * 2, speed = 500 + Math.random() * 900, spin = (Math.random() - 0.5) * 1400;
    bit.className = "absolute size-[1.1rem] rounded-[22%]";
    bit.style.cssText = `left:${x}px;top:${y}px;background:${colours[i % 6]}`;
    sky.append(bit);
    const path = Array.from({ length: 16 }, (_, step) => {
      const t = (step / 15) * 1.7;
      return { transform: `translate(${Math.sin(angle) * speed * t * 0.8}px, ${-Math.cos(angle) * speed * t + 1100 * t * t}px) rotate(${spin * t}deg)` };
    });
    bit.animate(path, { duration: 1700, delay: Math.random() * 60, fill: "backwards" });
  }
  setTimeout(() => sky.remove(), 1800);
}
