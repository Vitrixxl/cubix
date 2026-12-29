/**
 * The app's mixes of colours (native/ui/src/theme.rs), as the landing page's theme: a ground, what is written on it, the
 * colour that stands on it and what is written on that one; everything else is mixed from them. The page wears any of
 * them, by night or by day, as the app does.
 */
interface Duo { ground: string; ink: string; colour: string; on: string }
export interface Mix { id: string; name: string; night: Duo; day: Duo }

const duo = ([ground, ink, colour, on]: [string, string, string, string]): Duo => ({ ground, ink, colour, on });
/** Each of its two pages drawn for itself. */
const plain = (id: string, name: string, night: [string, string, string, string], day: [string, string, string, string]): Mix => ({ id, name, night: duo(night), day: duo(day) });
/** A deep colour and one that stands on it: by night the deep one is the ground, by day a breath of the other on white is. */
const two = (id: string, name: string, deep: string, colour: string): Mix => {
  const pale = mix("#ffffff", colour, 0.13);
  return { id, name, night: { ground: deep, ink: pale, colour, on: deep }, day: { ground: pale, ink: deep, colour, on: deep } };
};

type Rgb = readonly number[];
const rgb = (hex: string): Rgb => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
const hex = (c: Rgb) => "#" + c.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0")).join("");
function mix(a: string, b: string, k: number) { const from = rgb(a), to = rgb(b); return hex(from.map((v, i) => v + (to[i]! - v) * k)); }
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

/** The app's mixes, the plain ones first: one colour on a ground that has next to none. */
export const MIXES: Mix[] = [
  plain("blue", "Blue", ["#101319", "#f3f5fa", "#2f62e8", "#ffffff"], ["#f4f6fa", "#151a24", "#2f62e8", "#ffffff"]),
  plain("white", "White", ["#131417", "#f2f3f5", "#f2f3f5", "#131417"], ["#f5f5f4", "#1b1c1f", "#1b1c1f", "#ffffff"]),
  plain("sky", "Sky", ["#121a26", "#f0f5fb", "#8fc4ff", "#121a26"], ["#f2f6fb", "#121a26", "#8fc4ff", "#121a26"]),
  plain("green", "Green", ["#101614", "#eff6f2", "#4fce8f", "#101614"], ["#f3f7f4", "#15201b", "#14754f", "#ffffff"]),
  plain("orange", "Orange", ["#161413", "#f8f3ef", "#ff8f45", "#161413"], ["#f8f6f4", "#20160f", "#ff8f45", "#20160f"]),
  plain("ember", "Ember", ["#1d1029", "#fbeff7", "#ff7448", "#2a0d08"], ["#fdf4f0", "#26122e", "#ff7448", "#2a0d08"]),
  two("aubergine", "Aubergine", "#2b1838", "#ff9d78"),
  two("midnight", "Midnight", "#10243f", "#ffc65c"),
  two("fir", "Fir", "#14332c", "#f4b3c2"),
  two("slate", "Lilac", "#1b2436", "#c7b0ff"),
  two("petrol", "Coral", "#0a2d36", "#ff9a8a"),
  two("electric", "Lime", "#17164a", "#c9f26b"),
  two("cocoa", "Cocoa", "#2c1c17", "#9fc9f5"),
  two("grape", "Lemon", "#331447", "#ffe066"),
  two("graphite", "Mint", "#1c1c22", "#8fd6c0"),
  two("royal", "Candy", "#171f63", "#ffb0d8"),
  two("moss", "Moss", "#20290f", "#ffab5c"),
  two("ink", "Ink", "#121214", "#e9e1d2"),
];

/** How many of them, from the first, the page shows side by side on one picture (Landing.tsx Screens). */
export const SIDE_BY_SIDE = 9;
/** What a mix, by its place, shows of that picture, `width` wide, in pixels: its share, and the slant of its edges. */
export const slice = (i: number, width: number) => {
  const at = (share: number) => Math.round(Math.min(1, Math.max(0, share)) * width);
  return { left: at(i / SIDE_BY_SIDE - 0.035), right: at((i + 1) / SIDE_BY_SIDE + 0.035) };
};

/** The steps from the ground to the colour, the nearest to the colour first (theme.rs `SHADES`); then those of the page's bars, in order. */
const SHADES = [0.45, 0.32, 0.2], STAIRS = [0.17, 0.25, 0.33, 0.42, 0.52];
/** The page's variables for a mix, by night (`dark`) or by day: those of its components, then its own (globals.css html.landing). */
export function theme({ night, day }: Mix, dark: boolean): Record<string, string> {
  const { ground, ink, colour, on } = dark ? night : day, deep = night.ground,
    at = (k: number) => mix(ground, ink, k),
    quiet = at(dark ? 0.66 : 0.74),
    // White is written on a colour that is itself deep: what lies on it is deeper still, as the app's pebbles.
    deepens = contrast(on, "#000000") > contrast(colour, "#000000"),
    lies = (k: number) => (deepens ? mix(colour, "#000000", k * 1.6) : mix(colour, on, k)),
    // Said less on the colour, but still read there.
    less = [0.8, 0.86, 0.92, 0.96].map((k) => mix(colour, on, k)).find((c) => contrast(c, colour) >= 4.5) ?? on,
    // The colour as an ink on the ground, where it reads.
    said = contrast(colour, ground) >= 4.5 ? colour : ink,
    /** Shades of the colour, each with what reads best on it. */
    shaded = (name: string, list: number[]) => Object.fromEntries(list.flatMap((k, i) => {
      const shade = between(ground, colour, k), best = [[ink, on, ground], ["#ffffff", "#000000"]].map((inks) => inks.sort((a, b) => contrast(b, shade) - contrast(a, shade))[0]!).find((c) => contrast(c, shade) >= 4.5) ?? ink;
      return [[`${name}-${i + 1}`, shade], [`on-${name}-${i + 1}`, best]];
    }));
  return {
    background: ground,
    foreground: ink,
    card: at(0.07),
    "card-foreground": ink,
    popover: at(dark ? 0.1 : 0.04),
    "popover-foreground": ink,
    primary: said,
    "primary-foreground": said === colour ? on : ground,
    secondary: at(dark ? 0.12 : 0.08),
    "secondary-foreground": ink,
    muted: at(0.12),
    "muted-foreground": quiet,
    faint: quiet,
    accent: at(0.18),
    "accent-foreground": ink,
    border: at(0.16),
    input: at(0.16),
    ring: ink,
    destructive: dark ? "#ff7d6e" : "#bf2f24",
    success: dark ? "#6fdcab" : "#0f7a55",
    warning: dark ? "#f0b65c" : "#8f5a00",
    lilac: said,
    // The colour and what is written on it, whichever the hour, what is said less there, what lies on it; and the shades
    // between the ground and it, with what reads on them.
    deep,
    colour,
    on,
    "on-colour-quiet": less,
    "on-colour-line": lies(0.2),
    "on-colour-fill": lies(0.11),
    ...shaded("shade", SHADES),
    ...shaded("stair", STAIRS),
    // A cube's body and its hidden pieces, in the deep colour's own hue: it always lies on that one.
    "cube-body": mix(deep, "#000000", 0.45),
    "cube-hidden": mix(deep, "#ffffff", 0.26),
  };
}
