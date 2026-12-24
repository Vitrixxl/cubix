// Writes the guides (src/client/lib/guides.ts) as JSON for the native app: bun native/core/data/export-guides.ts
// The two whose page the web app draws by hand, the methods and the notation, are written out from the same data.
import { GUIDES, GUIDE_TEXT } from "../../../src/client/lib/guides";
import { CUBE_READING, PUZZLE_NOTATION, cubeNotation, type NotationSection } from "../../../src/client/lib/notation";
import { BLD_METHODS, METHODS } from "../../../src/shared/methods";
import { PUZZLES } from "../../../src/shared/puzzles";

const card = (s: NotationSection) => ({ h: s.title, p: s.text, examples: s.examples });
const more: Record<string, unknown[]> = {
  methodsGuide: PUZZLES.filter((p) => METHODS[p.id]?.length).flatMap((p) => [{ h: p.label }, { cards: [...METHODS[p.id], ...(BLD_METHODS[p.id] ?? [])].map((m) => ({ h: m.name, p: m.summary })) }]),
  notationGuide: [
    ...cubeNotation(4).flatMap((g) => [{ h: g.title }, { cards: [{ p: g.lead, examples: g.blocks.map((b) => b.move) }] }]),
    { h: "Reading an algorithm" },
    { cards: CUBE_READING.map(card) },
    ...PUZZLES.flatMap((p) => (PUZZLE_NOTATION[p.id] ? [{ h: p.label }, { cards: PUZZLE_NOTATION[p.id]!.map(card) }] : [])),
  ],
};
const guides = Object.entries(GUIDES).map(([id, g]) => ({ id, name: g.name, heading: g.heading, blocks: more[id] ?? GUIDE_TEXT[id as keyof typeof GUIDES] }));
await Bun.write(new URL("./guides.json", import.meta.url), JSON.stringify(guides));
