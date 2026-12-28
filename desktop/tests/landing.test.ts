import { describe, expect, test } from "bun:test";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, readdir, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createElement } from "react";
import { renderToString } from "react-dom/server";
import { CubeStill } from "../renderer/landing/CubeStill";
import { Landing } from "../renderer/landing/Landing";
import { FAQ, FEATURES, LANDING_CHARACTERS, SITE } from "../renderer/landing/content";
import { MIXES, contrast, theme } from "../renderer/landing/mixes";
import { landingDocument, llms, llmsFull, robots, sitemap, structuredData } from "../renderer/landing/document";
import { applyAlg, colorOf, solved, type CubeState } from "../../src/shared/cube";
import { INSPECTION, SCRAMBLE, SOLUTION, TURN_BACK, TURNS, loopScene, solveScene } from "../renderer/landing/solve";
import { cubeOrientation, cubeShapes } from "../../src/shared/cubeScene";
import { apartShapes } from "../renderer/landing/pieces";
import { setLanguage } from "../../src/client/i18n";
import { buildLanding } from "../web";

describe("the landing page", () => {
  test("renders whole without JavaScript: every feature, the questions", () => {
    const html = renderToString(createElement(Landing));
    expect(html).toContain("<h1");
    const text = html.replace(/<[^>]+>/g, "").replace(/&#x27;/g, "'");
    expect(text).toContain("The free speedcubing app");
    for (const id of ["timer", "learn", "algorithms", "training", "duel", "stats", "challenges"]) expect(text).toContain(FEATURES.find((f) => f.id === id)!.hook);
    for (const id of ["challenges", "download", "android", "linux"]) expect(html).toContain(`id="${id}"`);
    // No figures on the page: it shows what the app does.
    expect(text).not.toMatch(/6,500|1,737/);
    for (const item of FAQ) expect(html).toContain(item.question.replace(/'/g, "&#x27;"));
    expect(html).toContain("buymeacoffee.com");
    // The native app's page: it offers the app, never the web version.
    expect(html).not.toContain('href="/timer');
    expect(html).not.toContain("/api/mobile/apk");
    // The native apps, downloaded from the site itself (native/package.sh at each deployment).
    expect(html).toContain('href="/download/qbix-arm64.apk"');
    expect(html).toContain("cubix/native/install.sh");
    expect(html).not.toContain("smartCube");
  });

  test("tells search engines and language models what the site is", () => {
    const page = landingDocument({ body: "<main></main>", theme: { background: "#000" }, styles: ["/build/a.css"], scripts: ["/build/main-a.js"] });
    for (const tag of [`<link rel="canonical" href="${SITE}/" />`, 'property="og:image"', 'name="twitter:card"', 'name="description"', 'href="/llms.txt"']) expect(page).toContain(tag);
    const data = [...page.matchAll(/<script type="application\/ld\+json">(.*?)<\/script>/g)].map((m) => JSON.parse(m[1]!));
    expect(data.map((d) => d["@type"])).toEqual(["SoftwareApplication", "FAQPage", "WebSite"]);
    expect(data[0]!.offers.price).toBe("0");
    expect(data[1]!.mainEntity).toHaveLength(FAQ.length);
    expect((structuredData()[0] as { featureList: string[] }).featureList.length).toBeGreaterThan(20);
    expect(robots()).toContain(`Sitemap: ${SITE}/sitemap.xml`);
    expect(robots()).toContain("Disallow: /api/");
    expect(sitemap()).toContain(`<loc>${SITE}/</loc>`);
    expect(sitemap(["/timer?puzzle=333"])).not.toContain("lastmod");
    // A case is listed once, in English, without alternates in languages it is not written in.
    expect(sitemap(["/algorithms/OLL%2021?puzzle=333"])).toContain(`<url><loc>${SITE}/algorithms/OLL%2021?puzzle=333</loc></url>`);
    expect(sitemap(["/algorithms/OLL%2021?puzzle=333"])).not.toContain("/fr/algorithms");
    expect(llms()).toMatch(/^# Qbix\n\n> /);
    expect(llms()).toContain(`(${SITE}/llms-full.txt)`);
    for (const feature of FEATURES) expect(llmsFull()).toContain(`## ${feature.title}`);
  });

  test("has a page of its own in each language, each naming the others", async () => {
    await setLanguage("fr", false);
    try {
      const page = landingDocument({ language: "fr", body: "", theme: {}, styles: [], scripts: [] });
      expect(page).toContain('<html lang="fr"');
      expect(page).toContain(`<link rel="canonical" href="${SITE}/fr/" />`);
      expect(page).toContain(`<link rel="alternate" hreflang="x-default" href="${SITE}/" />`);
      expect(page).toContain("<title>Qbix : le chrono de speedcubing");
      expect(sitemap()).toContain(`<loc>${SITE}/de/</loc>`);
    } finally {
      await setLanguage("en", false);
    }
  });

  test("the cube at the top replays the world record: its official scramble, solved by its reconstruction", () => {
    // Every face of one colour, whichever way the cube is held.
    const uniform = (state: CubeState) => [0, 1, 2, 3, 4, 5].every((face) => [...Array(9).keys()].every((i) => colorOf(state, face * 9 + i) === colorOf(state, face * 9 + 4)));
    // Scrambled as the WCA does, white on top and green in front, then inspected and solved.
    const scrambled = applyAlg(solved(3), SCRAMBLE);
    expect(uniform(scrambled)).toBe(false);
    expect(uniform(applyAlg(scrambled, [INSPECTION, ...SOLUTION.map((step) => step.alg)].join(" ")))).toBe(true);
    expect(TURNS).toBe(32);
    const scene = solveScene(), loop = loopScene();
    expect(scene.states[0]).toEqual(Array.from(scrambled));
    expect(uniform(Uint16Array.from(scene.states.at(-1)!))).toBe(true);
    // The loop turns the solved cube back, scrambles it to the same cube, and ends where it began.
    expect(loop.states[TURN_BACK.split(" ").length + SCRAMBLE.split(" ").length]).toEqual(scene.states[0]!);
    expect(loop.states.at(-1)).toEqual(loop.states[0]!);
  });

  test("the cube's pieces come together into the very cube that then plays", () => {
    const scene = solveScene(), stickers = (shapes: ReturnType<typeof cubeShapes>) => shapes.filter((s) => !s.line && scene.colors.includes(s.color)).map(({ points, color }) => `${color} ${[0, 1].map((k) => Math.round((Math.min(...points.map((p) => p[k]!)) + Math.max(...points.map((p) => p[k]!))) * 2)).join()}`).sort();
    const together = stickers(apartShapes(scene, 0, cubeOrientation(), 0));
    expect(together).toHaveLength(27);
    expect(together).toEqual(stickers(cubeShapes(scene, 0)));
    // Apart, some of what the others hid comes in sight.
    expect(stickers(apartShapes(scene, 0, cubeOrientation(), 2)).length).toBeGreaterThan(20);
  });

  test("the scrambled cube is shown before any script runs", () => {
    const html = renderToString(createElement(Landing));
    expect(html).toContain('src="/assets/landing/cube.svg"');
    expect(renderToString(createElement(CubeStill)).match(/<polygon/g)!.length).toBeGreaterThan(27);
    // The app is shown by its own screenshots, taken in each of the mixes the page can wear.
    for (const shot of ["desk", "phone"]) {
      expect(html).toContain(`/assets/landing/${shot}-${MIXES[0]!.id}.avif`);
      for (const [i, mix] of MIXES.entries()) for (const part of i ? ["", "-slice"] : [""]) expect(existsSync(`${import.meta.dir}/../assets/landing/${shot}-${mix.id}${part}.avif`)).toBe(true);
    }
  });

  test("is built with its own texts alone in each language, and characters its font has", async () => {
    const out = await mkdtemp(join(tmpdir(), "landing-"));
    try {
      await buildLanding(out);
      const page = await readFile(join(out, "fr/index.html"), "utf8"), words = JSON.parse(/id="dictionary">(.*?)<\/script>/s.exec(page)![1]!) as Record<string, string>;
      // The whole dictionary has thousands.
      expect(Object.keys(words).length).toBeLessThan(400);
      for (const { question } of FAQ) expect(words[question]).toBeTruthy();
      const files = await readdir(join(out, "build")), chunk = files.find((name) => /^fr-\w+\.js$/.test(name))!;
      expect(await readFile(join(out, "build", chunk), "utf8")).toContain(words[FAQ[0]!.question]!.slice(0, 12));
      // desktop/scripts/subset-fonts.ts cuts Figtree to these.
      const shown = ["landing.html", ...["fr", "es", "it", "de"].map((id) => `${id}/index.html`)].map((name) => readFile(join(out, name), "utf8"));
      const text = (await Promise.all(shown)).map((html) => html.slice(html.indexOf("<body>")).replace(/<[^>]+>/g, "")).join("");
      expect([...new Set(text)].filter((c) => !LANDING_CHARACTERS.includes(c) && c >= " ")).toEqual([]);
    } finally {
      await rm(out, { recursive: true });
    }
  });

  test("the timer to try is whole before any script: its last times, their averages, its verdict", () => {
    const html = renderToString(createElement(Landing)), timer = html.slice(html.indexOf('id="timer"'), html.indexOf('id="algorithms"'));
    const text = timer.replace(/<!-- -->/g, "").replace(/<[^>]+>/g, "|");
    // The last times, the newest told, with how far it is from the one before.
    for (const part of ["12.64", "−1.59 s", "14.23", "13.76", "12.99", "OK", "+2", "DNF"]) expect(text).toContain(part);
    // The five of them without the best and the worst.
    expect(text).toMatch(/Ao5\|+13\.66/);
    expect(timer.match(/<button/g)).toHaveLength(1 + 5 + 3);
    // The colour is at the newest one, which alone is told.
    expect(timer.match(/aria-pressed="true"/g)).toHaveLength(2);
  });

  test("what the page writes reads on each mix of colours, by night and by day", () => {
    for (const mix of MIXES)
      for (const dark of [true, false]) {
        const c = theme(mix, dark), on = (ink: string, ground: string, least: number) => expect(`${mix.id} ${dark} ${ink}/${ground} ${contrast(c[ink]!, c[ground]!) >= least}`).toEndWith("true");
        for (const [ink, ground] of [["foreground", "background"], ["muted-foreground", "background"], ["deep", "colour"], ["on-colour-quiet", "colour"], ["primary-foreground", "primary"]]) on(ink!, ground!, 4.5);
        for (const i of [1, 2, 3]) on(`on-shade-${i}`, `shade-${i}`, 4.5);
        for (const i of [1, 2, 3, 4, 5, 6]) on(`on-tab-${i}`, `tab-${i}`, 4.5);
        // What is done of the day is written large.
        on("on-stair-1", "stair-1", 3);
      }
  });
});
