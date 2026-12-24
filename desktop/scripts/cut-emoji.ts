/**
 * The emoji people write to each other in the app, drawn in the text's colour: `bun desktop/scripts/cut-emoji.ts` takes
 * Noto Emoji from Google Fonts, at one weight, cut to the usual ones, and writes native/ui/assets/fonts/emoji.ttf.
 * All of them would weigh six times as much, in an app whose download is kept small.
 */
import subsetFont from "subset-font";

const SOURCE = "https://raw.githubusercontent.com/google/fonts/main/ofl/notoemoji/NotoEmoji%5Bwght%5D.ttf";
const OUT = "native/ui/assets/fonts/emoji.ttf";
/** Faces, hands, eyes and people's marks, hearts, parties, podiums, marks of a message, skin tones. */
const RANGES = [[0x1f600, 0x1f64f], [0x1f910, 0x1f92f], [0x1f970, 0x1f97a], [0x1f440, 0x1f450], [0x1f493, 0x1f49f], [0x1f380, 0x1f393], [0x1f3c1, 0x1f3c6], [0x1f947, 0x1f949], [0x1f4a0, 0x1f4af], [0x1f7e5, 0x1f7e9], [0x1fae0, 0x1fae3], [0x1f3fb, 0x1f3ff]];
const OTHERS = "❤✨⭐✅❌⚡⬛⬜✊✋✌✍☝☺☹⏱⏰⌛❄❓❗🔥🚀🚫🎲🧩🧊🤘🧠🌟🍀🍕🍻🎯📈📉📷🚨🫶\u{fe0f}\u{200d}";

const text = RANGES.map(([a, b]) => Array.from({ length: b - a + 1 }, (_, i) => String.fromCodePoint(a + i)).join("")).join("") + OTHERS;
const font = Buffer.from(await (await fetch(SOURCE)).arrayBuffer());
const cut = await subsetFont(font, text, { targetFormat: "truetype", variationAxes: { wght: 500 } });
await Bun.write(OUT, cut);
console.log(`emoji.ttf: ${[...text].length} emoji, ${cut.length} bytes`);
