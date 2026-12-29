/**
 * The landing page's pictures (desktop/assets/landing), all taken headless: the native app on example data, on a computer
 * and on a phone, in each of its mixes of colours; then the social image, the top of the landing page itself.
 *
 *   (cd native && cargo build --profile quick -p qbix-bench) && bun desktop/scripts/landing-shots.ts
 *
 * CHROMIUM: a browser of the system, when Playwright has not downloaded its own.
 */
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium } from "playwright";
import sharp from "sharp";
import catalog from "../../data/catalog.json";
import { MIXES, SIDE_BY_SIDE, slice } from "../renderer/landing/mixes";
import { buildLanding } from "../web";

const root = resolve(import.meta.dir, "../.."), out = join(root, "desktop/assets/landing");
const work = await mkdtemp(join(tmpdir(), "landing-shots-"));

/** A cuber's data: an average of twelve seconds, most of the first two layers learned. */
const TIMES = [12740, 13210, 11980, 12560, 12100, 11890, 12980, 13240, 12180, 11610, 12720, 12320, 13170, 11870, 11240];
const TO_LEARN = new Set(["F2L 1", "F2L 2", "F2L 8", "F2L 20", "F2L 21", "F2L 31", "F2L 40"]);
const minutes = (n: number) => new Date(Date.now() - n * 60_000).toISOString();
const data = (mix: string) => ({
  settings: { context: { puzzle: "333", solve_mode: "standard", scramble_type: "normal" }, language: "en", server: "http://127.0.0.1:9", onboarded: true, prefs: { "theme.pair": mix, "theme.mode": "dark", "algs.step.cfop": "1" } },
  sessions: [{ id: 1, mode: "playground", created_at: minutes(60) }],
  solves: TIMES.map((time_ms, i) => ({ id: i + 1, session_id: 1, time_ms, penalty: "none", created_at: minutes(3 + 2 * (TIMES.length - i)) })),
  learned: Object.fromEntries(catalog.cases.filter((c) => c.set === "f2l" && !TO_LEARN.has(c.id)).map((c) => [c.id, []])),
  current: { "333:standard:normal": 1 },
});

async function shot(mix: string, name: string, size: [number, number], scale: number, section: string) {
  const dir = await mkdtemp(join(work, "data-")), png = join(work, `${name}-${mix}.png`);
  await writeFile(join(dir, "qbix.json"), JSON.stringify(data(mix)));
  // `--mouse`: without the room Android's bars would have. The same scramble in every mix, which takes a moment to come:
  // the page shows a slice of each side by side.
  const bench = [join(root, "native/target/quick/qbix-bench"), "--data", dir, "--size", size.join("x"), "--scale", String(scale), "--mouse", "--env", `QBIX_SECTION=${section}`, "--env", "QBIX_SEED=1", "--out", work, `settle; net 2; settle; shot ${name}-${mix}`];
  if (await Bun.spawn(bench, { stdout: "ignore", stderr: "inherit" }).exited) throw new Error(`No capture of ${name}, ${mix}`);
  // Whole, and the slice of it shown beside the others' (the first mix is always whole, the last ones are never beside).
  const avif = { quality: 60, effort: 6, chromaSubsampling: "4:4:4" } as const, i = MIXES.findIndex((m) => m.id === mix), { width, height } = await sharp(png).metadata(), { left, right } = slice(i, width);
  await sharp(png).avif(avif).toFile(join(out, `${name}-${mix}.avif`));
  if (i && i < SIDE_BY_SIDE) await sharp(png).extract({ left, top: 0, width: right - left, height }).avif(avif).toFile(join(out, `${name}-${mix}-slice.avif`));
}
// Six at once: each is an app of its own, starting in a second or two.
const jobs = MIXES.flatMap(({ id }) => [() => shot(id, "desk", [1440, 900], 1.5, "algs"), () => shot(id, "phone", [392, 844], 1.5, "timer")]);
await Promise.all(Array.from({ length: 6 }, async () => {
  for (let job = jobs.shift(); job; job = jobs.shift()) await job();
}));

// The social image: the page's own top, at the size link previews draw.
const site = join(work, "site");
await buildLanding(site);
const server = Bun.serve({ port: 0, fetch: async (request) => { const path = new URL(request.url).pathname; const file = Bun.file(join(site, path === "/" ? "landing.html" : path)); return (await file.exists()) ? new Response(file) : new Response(null, { status: 404 }); } });
const browser = await chromium.launch({ headless: true, executablePath: process.env.CHROMIUM });
const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, colorScheme: "dark", reducedMotion: "reduce" });
await page.goto(server.url.href);
// What a picture cannot be pressed for goes; the bars keep the whole of it.
await page.addStyleTag({ content: "header a[href='#download'],header nav,header [data-action=language],main>section:first-child>div>.on-colour{display:none!important}main>section:first-child>div{height:566px!important;min-height:0!important}main>section:first-child>div>div{min-height:0!important}h1{font-size:100px!important}" });
await page.waitForTimeout(500);
await page.screenshot({ path: join(out, "og.png") });
await browser.close();
await server.stop(true);
await rm(work, { recursive: true, force: true });
console.log(`${MIXES.length * 2} captures and the social image, in ${out}`);
