/**
 * The app's icon font, cut to the icons it draws (native/ui/src/icon.rs): `bun desktop/scripts/cut-icons.ts` writes
 * native/ui/assets/fonts/lucide.ttf from source/lucide.ttf. Run again when an icon is added there; a test of the app says when it was not.
 */
import subsetFont from "subset-font";

const DIR = "native/ui/assets/fonts";
const icons = [...(await Bun.file("native/ui/src/icon.rs").text()).matchAll(/\\u\{([0-9a-f]+)\}/g)].map((m) => String.fromCodePoint(parseInt(m[1], 16))).join("");
const cut = await subsetFont(Buffer.from(await Bun.file(`${DIR}/source/lucide.ttf`).arrayBuffer()), icons, { targetFormat: "truetype" });
await Bun.write(`${DIR}/lucide.ttf`, cut);
console.log(`lucide.ttf: ${icons.length} icons, ${cut.length} bytes`);
