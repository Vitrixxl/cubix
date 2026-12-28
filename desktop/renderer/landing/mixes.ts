/**
 * The app's mixes of two colours (native/ui/src/theme.rs), as the landing page's theme: a deep ground and the colour that
 * stands on it, everything else mixed from them. The page wears any of them, by night or by day, as the app does.
 */
export interface Mix { id: string; name: string; deep: string; colour: string }
export const MIXES: Mix[] = [
  { id: "ember", name: "Ember", deep: "#1d1029", colour: "#ff7448" },
  { id: "midnight", name: "Midnight", deep: "#10243f", colour: "#ffc65c" },
  { id: "fir", name: "Fir", deep: "#14332c", colour: "#f4b3c2" },
  { id: "slate", name: "Lilac", deep: "#1b2436", colour: "#c7b0ff" },
  { id: "petrol", name: "Coral", deep: "#0a2d36", colour: "#ff9a8a" },
  { id: "electric", name: "Lime", deep: "#17164a", colour: "#c9f26b" },
  { id: "cocoa", name: "Cocoa", deep: "#2c1c17", colour: "#9fc9f5" },
  { id: "grape", name: "Lemon", deep: "#331447", colour: "#ffe066" },
  { id: "graphite", name: "Mint", deep: "#1c1c22", colour: "#8fd6c0" },
  { id: "royal", name: "Candy", deep: "#171f63", colour: "#ffb0d8" },
  { id: "moss", name: "Moss", deep: "#20290f", colour: "#ffab5c" },
  { id: "ink", name: "Ink", deep: "#121214", colour: "#e9e1d2" },
];

/** What a mix, by its place, shows of a picture `width` wide when all are side by side (Landing.tsx Screens), in pixels:
 * its share, and the slant of its edges. */
export const slice = (i: number, width: number) => {
  const at = (share: number) => Math.round(Math.min(1, Math.max(0, share)) * width);
  return { left: at(i / MIXES.length - 0.035), right: at((i + 1) / MIXES.length + 0.035) };
};

type Rgb = readonly number[];
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
const hex = (c: Rgb) => "#" + c.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0")).join("");
const mix = (a: string, b: string, k: number) => { const from = rgb(a), to = rgb(b); return hex(from.map((v, i) => v + (to[i]! - v) * k)); };
const linear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4),
  curved = (v: number) => (v <= 0.0031308 ? v * 12.92 : 1.055 * Math.max(v, 0) ** (1 / 2.4) - 0.055);
const light = (c: string) => { const [r, g, b] = rgb(c).map(linear); return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!; };
/** How much two colours stand apart (WCAG's contrast). */
export const contrast = (a: string, b: string) => { const [low, high] = [light(a), light(b)].sort((x, y) => x - y); return (high! + 0.05) / (low! + 0.05); };

/** A colour in OKLab: its lightness, then how far it is from grey along two axes. */
function lab(c: string) {
  const [r, g, b] = rgb(c).map(linear) as [number, number, number];
  const [x, y, z] = [0.41222146 * r + 0.53633255 * g + 0.051445995 * b, 0.2119035 * r + 0.6806995 * g + 0.10739696 * b, 0.08830246 * r + 0.28171885 * g + 0.6299787 * b].map(Math.cbrt) as [number, number, number];
  return [0.21045426 * x + 0.7936178 * y - 0.004072047 * z, 1.9779985 * x - 2.4285922 * y + 0.4505937 * z, 0.025904037 * x + 0.78277177 * y - 0.80867577 * z] as const;
}
function fromLab(l: number, a: number, b: number) {
  const [x, y, z] = [l + 0.39633778 * a + 0.21580376 * b, l - 0.105561346 * a - 0.06385417 * b, l - 0.08948418 * a - 1.2914855 * b].map((v) => v ** 3) as [number, number, number];
  return hex([4.0767417 * x - 3.3077116 * y + 0.23096994 * z, -1.268438 * x + 2.6097574 * y - 0.34131938 * z, -0.0041960863 * x - 0.7034186 * y + 1.7076147 * z].map(curved));
}
/** `k` of the way from a ground to a colour. Two hues across the wheel would meet in grey: there the colour keeps its own, darker. */
export function between(ground: string, colour: string, k: number): string {
  const g = lab(ground), c = lab(colour);
  if (g[1] * c[1] + g[2] * c[2] >= -0.0004) return mix(ground, colour, k);
  const at = (k: number) => { const chroma = 0.35 + 0.65 * k; return fromLab(g[0] + (c[0] - g[0]) * k, c[1] * chroma, c[2] * chroma); };
  return k >= 0.2 ? at(k) : mix(ground, at(0.2), k / 0.2);
}

/** The steps from the ground to the colour, the nearest to the colour first; then that of what is done; then those of the tabs
 * beside a panel, brighter as they are nearer to its own (native/ui/src/timer.rs). */
const SHADES = [0.45, 0.32, 0.2], STAIRS = [0.16], TABS = [0.36, 0.31, 0.26, 0.21, 0.16, 0.12];
/** The page's variables for a mix, by night (`dark`) or by day: those of its components, then its own (globals.css html.landing). */
export function theme({ deep, colour }: Mix, dark: boolean): Record<string, string> {
  const pale = mix("#ffffff", colour, 0.13),
    [ground, ink] = dark ? [deep, pale] : [pale, deep],
    at = (k: number) => mix(ground, ink, k),
    quiet = at(dark ? 0.66 : 0.74),
    /** Shades of the colour, each with what reads best on it. */
    shaded = (name: string, list: number[]) => Object.fromEntries(list.flatMap((k, i) => {
      const shade = between(ground, colour, k);
      return [[`${name}-${i + 1}`, shade], [`on-${name}-${i + 1}`, contrast(ink, shade) > contrast(deep, shade) ? ink : deep]];
    }));
  return {
    background: ground,
    foreground: ink,
    card: at(0.06),
    "card-foreground": ink,
    popover: at(dark ? 0.1 : 0.04),
    "popover-foreground": ink,
    primary: dark ? colour : deep,
    "primary-foreground": dark ? deep : colour,
    secondary: at(0.1),
    "secondary-foreground": ink,
    muted: at(0.1),
    "muted-foreground": quiet,
    faint: quiet,
    accent: at(0.17),
    "accent-foreground": ink,
    border: at(0.16),
    input: at(0.16),
    ring: ink,
    destructive: dark ? "#ff7d6e" : "#bf2f24",
    success: dark ? "#6fdcab" : "#0f7a55",
    warning: dark ? "#f0b65c" : "#8f5a00",
    lilac: dark ? colour : deep,
    // The two colours whichever the hour, what is said less on the colour, and the shades between with what reads on them.
    deep,
    colour,
    "on-colour-quiet": mix(colour, deep, 0.8),
    "on-colour-line": mix(colour, deep, 0.2),
    "on-colour-fill": mix(colour, deep, 0.1),
    ...shaded("shade", SHADES),
    ...shaded("stair", STAIRS),
    ...shaded("tab", TABS),
    // A cube's body and its hidden pieces, in the deep colour's own hue: it always lies on that one.
    "cube-body": mix(deep, "#000000", 0.45),
    "cube-hidden": mix(deep, "#ffffff", 0.26),
  };
}
