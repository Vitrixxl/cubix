/**
 * The native app's letters: `bun desktop/scripts/cut-letters.ts` writes native/ui/assets/fonts/Figtree-*.ttf, the four
 * weights it draws, from the variable font beside them (source/Figtree.ttf), and Onest-other.ttf: the letters Figtree lacks
 * (Cyrillic…), for what people write to each other.
 */
import subsetFont from "subset-font";

const DIR = "native/ui/assets/fonts";
/** The characters a font has, as fontconfig says them: "20-7e a0-17f". */
const letters = (file: string) => Bun.spawnSync(["fc-query", "--format", "%{charset}\n", file]).stdout.toString().split("\n")[0].trim().split(/\s+/).flatMap((range) => {
  const [from, to = from] = range.split("-").map((code) => parseInt(code, 16));
  return Array.from({ length: to - from + 1 }, (_, i) => from + i);
});
const write = async (from: string, to: string, codes: number[], weight?: number) => {
  const out = await subsetFont(Buffer.from(await Bun.file(`${DIR}/source/${from}`).arrayBuffer()), codes.map((code) => String.fromCodePoint(code)).join(""), { targetFormat: "truetype", ...(weight && { variationAxes: { wght: weight } }) });
  await Bun.write(`${DIR}/${to}`, out);
  console.log(`${to}: ${out.length} bytes`);
};
const figtree = letters(`${DIR}/source/Figtree.ttf`);
for (const weight of [400, 500, 600, 700]) await write("Figtree.ttf", `Figtree-${weight}.ttf`, figtree, weight);
await write("Onest-400.ttf", "Onest-other.ttf", letters(`${DIR}/source/Onest-400.ttf`).filter((code) => !figtree.includes(code)));
