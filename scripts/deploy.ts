/**
 * Deploy the current `main` commit: push, build the native app on this machine and send it to the server's
 * repository, outside git; when the API changed since the commit the server runs, build its image here too, load it on
 * the Raspberry Pi and wait until it answers with this commit; then point dist/web, which its container reads
 * at every request (compose.yaml), at the new build, and check the server gives it. The landing page goes with the native
 * apps it offers; the web app is no longer built: the one the server has stays as it is.
 *
 *   bun scripts/deploy.ts              full deployment
 *   bun scripts/deploy.ts --no-push    main is pushed already (scripts/deploy-background.ts deploys a copy of it)
 *   bun scripts/deploy.ts --apk        the APKs are made again even if the phones do not need it (native/package.sh)
 *
 * `CUBIX_PI` (ssh target) and `CUBIX_ORIGIN` (public API) override the defaults.
 */
import { spawn, spawnSync } from "node:child_process";
import { closeSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { readdir, readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join, relative, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const PI = process.env.CUBIX_PI ?? "vitrix@82.67.236.74";
const ORIGIN = (process.env.CUBIX_ORIGIN ?? "https://cubix.vitrixxl.fr").replace(/\/$/, "");
const APP = process.env.CUBIX_APP ?? "cubix";
const noPush = process.argv.includes("--no-push");

const run = (command: string, args: string[], env = process.env) => {
  console.log(`$ ${command} ${args.join(" ")}`);
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", env });
  if (result.status !== 0) { console.error(`${command} failed with status ${result.status}`); process.exit(result.status ?? 1); }
};
const git = (...args: string[]) => spawnSync("git", args, { cwd: root, encoding: "utf8" }).stdout.trim();
const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

const head = git("rev-parse", "HEAD");
const build = Math.floor(Number(git("log", "-1", "--format=%ct")) / 60);
if (git("status", "--porcelain")) console.warn("Warning: the working tree has uncommitted changes; only the committed HEAD is deployed.");
if (!noPush && git("rev-parse", "--abbrev-ref", "HEAD") !== "main") console.warn("Warning: not on main.");
console.log(`Deploying ${head.slice(0, 7)} (build ${build})`);

async function release(): Promise<Record<string, unknown> | null> {
  try {
    const response = await fetch(`${ORIGIN}/api/mobile/release`, { signal: AbortSignal.timeout(10000) });
    return response.ok ? await response.json() : null;
  } catch { return null; }
}

if (!noPush) run("git", ["push"]);
// The server gets a new image and restarts only when what its image is made of changed since the commit it runs; otherwise
// only the web app goes, which the server reads at every request.
const running = String((await release())?.commit ?? "");
const known = running !== "" && spawnSync("git", ["cat-file", "-e", `${running}^{commit}`], { cwd: root }).status === 0;
const api = !known || spawnSync("git", ["diff", "--quiet", running, "HEAD", "--", "api", "data", "Dockerfile", "compose.yaml", ".dockerignore", ":(exclude)api/README.md"], { cwd: root }).status !== 0;
console.log(api ? "The API changed: its image is built here and loaded on the server." : `The API is unchanged since ${running.slice(0, 7)}: only the landing page and the app to download are deployed.`);
// The API's image, for the Pi's architecture, is built here from the commit while the app is: never on the Pi, whose
// memory a build fills. Its output goes to a log, so it does not interleave with the app's build.
const pi = `/srv/pihost/apps/${APP}`;
const IMAGE = "cubix-api:local"; // compose.yaml's
const IMAGE_LOG = resolve(root, "dist/image.log");
mkdirSync(resolve(root, "dist"), { recursive: true });
const image = api && new Promise<number>((done) => {
  const log = openSync(IMAGE_LOG, "w");
  // Always the same folder: rdock drops a Dockerfile's old layers, which it knows by its path.
  const context = join(homedir(), ".cache/cubix-deploy/image");
  // An rdock from before --platform makes an image for this machine, which the Pi could not run, and says arm64 of it all the
  // same: the program itself is looked at (the machine its ELF header names, 0xb7 for arm64).
  const script = `set -e; rm -rf "$0"; mkdir -p "$0"; git archive ${head} Dockerfile api data | tar -xf - -C "$0"
rdock build --platform linux/arm64 --build-arg CUBIX_BUILD_NUMBER=${build} --build-arg CUBIX_COMMIT=${head} -t ${IMAGE} "$0"
id=$(rdock create ${IMAGE}); rdock cp "$id:/usr/local/bin/cubix-api" "$0/program"; rdock rm "$id" > /dev/null
[ "$(od -An -tx1 -j18 -N1 "$0/program" | tr -d ' ')" = b7 ] || { echo "This rdock does not build for arm64: update it."; exit 1; }`;
  // The build number and the commit go to the image as build arguments: it reads no git history.
  spawn("bash", ["-o", "pipefail", "-c", script, context], { cwd: root, stdio: ["ignore", log, log] })
    .on("exit", (code) => { closeSync(log); done(code ?? 1); });
});
// Away from dist/web, which the development server serves.
const WEB = resolve(root, "dist/deploy");
rmSync(WEB, { recursive: true, force: true });
run("bun", ["desktop/web.ts", "--landing", WEB]);
// The native apps the landing page offers (native/package.sh), built into the main checkout's target so that only what
// changed since the last deployment is compiled again. The APKs the site has stay as long as they run this build.
const offered = async (file: string) => fetch(`${ORIGIN}/download/${file}`, { signal: AbortSignal.timeout(10000) }).then((r) => (r.ok ? r.text() : null)).catch(() => null);
const apk = process.argv.includes("--apk") ? null : await offered("qbix.json");
run("sh", ["native/package.sh", join(WEB, "download"), ...(apk ? [String(JSON.parse(apk).build)] : [])], { ...process.env, CARGO_TARGET_DIR: resolve(process.env.ROOT ?? root, "native/target") });
// Unpacked in a directory of its own beside the one served. Only what differs from the build served goes: the rest is
// hard-linked from it (the case diagrams and the phone app seldom change; the pages change with the app's scripts).
// Each build's list of files and their hashes is kept beside it, in files/, outside what the server serves.
const dist = `${pi}/repo/dist`;
const sums = new Map(await Promise.all((await readdir(WEB, { recursive: true, withFileTypes: true })).filter((entry) => entry.isFile()).map(async (entry) => {
  const path = join(entry.parentPath, entry.name);
  return [relative(WEB, path), new Bun.CryptoHasher("sha1").update(await readFile(path)).digest("hex")] as const;
})));
const served = new Map(spawnSync("ssh", [PI, `cat ${dist}/files/"$(readlink ${dist}/web)" 2>/dev/null || true`], { encoding: "utf8", maxBuffer: 1 << 28 }).stdout
  .split("\n").filter(Boolean).map((line) => line.split("\t") as [string, string]));
// Sorted: each page beside its neighbours, whose likeness zstd finds again (it halves what goes).
const changed = [...sums].filter(([path, sum]) => served.get(path) !== sum).map(([path]) => path).sort();
// The build served keeps everything this one does not bring (the web app as it was last built).
writeFileSync(join(WEB, ".files"), [...new Map([...served, ...sums])].map((entry) => entry.join("\t")).join("\n") + "\n");
writeFileSync(resolve(root, "dist/deploy.list"), [".files", ...changed].join("\n") + "\n");
console.log(`Sending ${changed.length} of ${sums.size} files.`);
// tar replaces a file it extracts over by a new one: a hard-linked file of the build served stays as it is.
run("bash", ["-o", "pipefail", "-c", `tar -C "${WEB}" -cf - --verbatim-files-from -T "${resolve(root, "dist/deploy.list")}" | zstd -3 -T0 -q | ssh ${PI} 'set -e; mkdir -p ${dist}/files; cd ${dist}; rm -rf next; ${served.size ? "cp -al web/. next" : "mkdir next"}; zstd -dcq | tar -xf - -C next; cd next; name=web-$(date +%s); mv .files ../files/$name; cd ..; mv next $name'`]);
if (image) {
  if ((await image) !== 0) {
    console.error(`Building the API's image failed: ${IMAGE_LOG}\n${readFileSync(IMAGE_LOG, "utf8").slice(-2000)}`);
    process.exit(1);
  }
  run("bash", ["-o", "pipefail", "-c", `rdock save ${IMAGE} | zstd -3 -T0 -q | ssh ${PI} 'set -o pipefail; zstd -dcq | rdock load'`]);
  run("ssh", [PI, "pihost", "update", APP]);
}
// dist/web then links to the new build, renamed over the old link at once; the previous build stays for the pages
// still open on it, older ones go.
run("ssh", [PI, `set -e; cd ${dist}; [ -L web ] || rm -rf web; ln -sfn "$(ls -d web-* | sort | tail -n 1)" web.next; mv -T web.next web; for old in $(ls -d web-* | sort | head -n -2); do rm -rf "$old" "files/$old"; done`]);
if (api) {
  // pihost returns once compose is up; wait until the new binary answers with this commit.
  const deadline = Date.now() + 5 * 60 * 1000;
  for (;;) {
    const info = await release();
    if (info?.commit === head) break;
    if (Date.now() > deadline) { console.error(`The server still reports ${info?.commit ?? "no commit"}; expected ${head}.`); process.exit(1); }
    await sleep(3000);
  }
  console.log(`Server runs ${head.slice(0, 7)}.`);
}
// The server must give this build's app: what runs without being installed, the APK, the computers' programs.
for (const file of ["app.json", "qbix.json", "linux-x86_64.json", "windows-x86_64.json", "apt/InRelease"].filter((name) => sums.has(`download/${name}`))) {
  if ((await offered(file)) !== readFileSync(resolve(WEB, "download", file), "utf8")) { console.error(`${ORIGIN}/download/${file} is not this build's.`); process.exit(1); }
}
console.log("App served.");
