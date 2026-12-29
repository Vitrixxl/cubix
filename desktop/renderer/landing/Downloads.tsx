/**
 * Where the page offers the app: one system at a time, the reader's own first, and on Linux one way for each family of
 * distributions. Every way is written in the page, for whoever reads it without a script (globals.css, `[data-panel]`).
 * The files come from native/package.sh, at each deployment.
 */
import { useEffect, useState, type ReactNode } from "react";
import { Check, Copy, Download, Monitor, Smartphone, type LucideIcon } from "lucide-react";
import { clsx as cn } from "cn/lite";
import { tr } from "../../../src/client/i18n";
import { SITE, SOURCE } from "./content";

const FILES = "/download/", WINDOWS = `${FILES}qbix-windows-x86_64.exe`, APPIMAGE = `${FILES}qbix-x86_64.AppImage`, DEB = `${FILES}apt/qbix_amd64.deb`;
/** What a terminal is given, whole lines to copy. */
const APPIMAGE_LINE = `mkdir -p ~/.local/bin && curl -fL ${SITE}${APPIMAGE} -o ~/.local/bin/qbix && chmod +x ~/.local/bin/qbix && ~/.local/bin/qbix`;
const ARCH_LINE = `mkdir -p qbix && cd qbix && curl -fLO ${SITE}${FILES}PKGBUILD && makepkg -si`;
const SOURCE_LINE = `git clone --depth 1 ${SOURCE} && cubix/native/install.sh`;

type System = "android" | "windows" | "linux" | "apple";
const SYSTEMS: { id: System; name: string }[] = [
  { id: "android", name: "Android" },
  { id: "windows", name: "Windows" },
  { id: "linux", name: "Linux" },
  { id: "apple", name: "macOS, iPhone" },
];
/** The reader's system, as their browser says it; its ways on Linux, by the distributions that say who they are. */
function useSystem() {
  const [system, setSystem] = useState<System | null>(null);
  useEffect(() => {
    const said = navigator.userAgent;
    setSystem(/Android|CrOS/.test(said) ? "android" : /Windows/.test(said) ? "windows" : /Mac|iPhone|iPad/.test(said) ? "apple" : /Linux|X11/.test(said) ? "linux" : null);
  }, []);
  return system;
}
/** The Android app: a phone's, half the weight, unless the device says it has another processor. */
function useApk() {
  const [apk, setApk] = useState(`${FILES}qbix-arm64.apk`);
  useEffect(() => { if (/Android|CrOS/.test(navigator.userAgent) && /x86/.test(navigator.userAgent + navigator.platform)) setApk(`${FILES}qbix.apk`); }, []);
  return apk;
}

export function Action({ href, download, main, icon: Icon, children }: { href: string; download?: boolean; main?: boolean; icon?: LucideIcon; children: ReactNode }) {
  return (
    <a href={href} download={download ? "" : undefined} className={cn(main ? "btn-main" : "btn", "inline-flex min-h-14 items-center justify-center gap-2.5 rounded-full px-7 text-base font-semibold")}>
      {Icon && <Icon className="size-5" aria-hidden="true" />}
      {children}
    </a>
  );
}

/** The app for the reader's system, wherever the page offers it, and the way to the others. */
export function Get() {
  const system = useSystem(), apk = useApk();
  const [href, label, icon] = system === "windows" ? [WINDOWS, tr("Download for Windows"), Monitor] as const : system === "linux" ? ["#download", tr("Download for Linux"), Monitor] as const : [apk, tr("Download for Android"), Smartphone] as const;
  return (
    <div className="flex flex-wrap gap-2.5 max-sm:flex-col">
      <Action main download={href !== "#download"} href={href} icon={icon}>{label}</Action>
      <Action href="#download">{tr(system === "windows" || system === "linux" ? "Other systems" : "Windows and Linux")}</Action>
    </div>
  );
}

/** A line for the terminal, and the button that copies it. */
function Line({ children }: { children: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const wait = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(wait);
  }, [copied]);
  const Icon = copied ? Check : Copy;
  return (
    <div className="flex items-stretch gap-2 max-sm:flex-col">
      <code className="flex min-w-0 flex-1 items-center rounded-3xl bg-(--deep) px-6 py-4 font-mono text-sm leading-relaxed break-all text-white select-all">{children}</code>
      <button type="button" onClick={() => void navigator.clipboard.writeText(children).then(() => setCopied(true), () => {})} className="btn inline-flex min-h-12 min-w-32 cursor-pointer items-center justify-center gap-2 rounded-3xl px-5 text-base font-semibold">
        <Icon className="size-4" aria-hidden="true" />
        {tr(copied ? "Copied" : "Copy")}
      </button>
    </div>
  );
}

/** Each way on Linux: for whom, what to do, who brings the next versions. */
const WAYS: { id: string; name: string; what: string; how: string; next: string; act?: { href: string; label: string }; line?: string }[] = [
  { id: "appimage", name: "Any distribution", what: "AppImage", how: "Make the file executable, then open it. Or let this line do it all and add Qbix to your applications:", next: "Qbix updates itself.", act: { href: APPIMAGE, label: "Download the AppImage" }, line: APPIMAGE_LINE },
  { id: "deb", name: "Ubuntu, Debian, Mint", what: ".deb", how: "Open the file: your system installs it.", next: "The next versions come with your system's updates.", act: { href: DEB, label: "Download the .deb" } },
  { id: "arch", name: "Arch, Manjaro", what: "PKGBUILD", how: "This line makes the package that the AUR will soon have:", next: "Run it again for the next version.", line: ARCH_LINE },
  { id: "source", name: "From source", what: "Rust", how: "This line fetches the code, builds it (Rust is needed) and adds Qbix to your applications:", next: "Pull the code and run install.sh again for the next version.", line: SOURCE_LINE },
];

/** What is chosen among a few: the app's segments. */
function Segments<T extends string>({ label, all, value, onValue }: { label: string; all: { id: T; name: string }[]; value: T; onValue: (id: T) => void }) {
  return (
    <div role="group" aria-label={label} className="flex w-fit max-w-full gap-1 rounded-[1.75rem] bg-secondary p-1.5 max-sm:grid max-sm:w-full max-sm:grid-cols-2">
      {all.map(({ id, name }) => (
        <button key={id} type="button" aria-pressed={id === value} onClick={() => onValue(id)} className={cn("min-h-11 cursor-pointer rounded-full px-5 text-base font-semibold whitespace-nowrap transition-colors max-sm:px-2", id === value ? "btn-main" : "hover:bg-accent")}>{name}</button>
      ))}
    </div>
  );
}

const Panel = ({ id, open, children }: { id: string; open: boolean; children: ReactNode }) => <div id={id} data-panel hidden={!open} className="scroll-mt-24 pt-8 md:pt-10">{children}</div>;
const SAID = "max-w-[52ch] text-lg leading-relaxed text-pretty";

export function Downloads() {
  const system = useSystem(), apk = useApk(), [chosen, choose] = useState<System | null>(null), [way, setWay] = useState("appimage");
  // Linux says no more of itself than its family, but for Ubuntu.
  useEffect(() => { if (/Ubuntu|Debian/.test(navigator.userAgent)) setWay("deb"); }, []);
  const shown = chosen ?? system ?? "android";
  return (
    <div>
      <Segments label={tr("Your system")} all={SYSTEMS} value={shown} onValue={choose} />
      <Panel id="android" open={shown === "android"}>
        <div className="flex flex-col items-start gap-6">
          <p className={SAID}>{tr("Open the file on your phone and allow installing from your browser when Android asks.")} {tr("Qbix updates itself.")}</p>
          <Action main download href={apk} icon={Download}>{tr("Download for Android")}</Action>
        </div>
      </Panel>
      <Panel id="windows" open={shown === "windows"}>
        <div className="flex flex-col items-start gap-6">
          <p className={SAID}>{tr("Open the file: Qbix adds itself to the Start menu, then updates itself.")}</p>
          <Action main download href={WINDOWS} icon={Download}>{tr("Download for Windows")}</Action>
          <p className="pebble max-w-[52ch] px-6 py-4 text-base leading-relaxed text-pretty">{tr("The first time, Windows says that it does not know Qbix: press “More info”, then “Run anyway”.")}</p>
        </div>
      </Panel>
      <Panel id="linux" open={shown === "linux"}>
        <div role="group" aria-label={tr("Your distribution")} className="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
          {WAYS.map(({ id, name, what }) => (
            <button key={id} type="button" aria-pressed={id === way} onClick={() => setWay(id)} className={cn("flex cursor-pointer flex-col gap-1 rounded-(--pebble) px-7 py-6 text-left transition-[background-color,transform] active:scale-[0.98]", id === way ? "btn-main" : "btn")}>
              <span className="text-xl leading-tight font-semibold tracking-[-0.02em]">{tr(name)}</span>
              <span className="text-base font-medium opacity-85">{tr(what)}</span>
            </button>
          ))}
        </div>
        {WAYS.map(({ id, how, next, act, line }) => (
          <div key={id} data-panel hidden={id !== way} className="pt-8">
            <div className="flex max-w-[64rem] flex-col items-start gap-5">
              {act && <Action main download href={act.href} icon={Download}>{tr(act.label)}</Action>}
              <p className={SAID}>{tr(how)}</p>
              {line && <div className="w-full"><Line>{line}</Line></div>}
              <p className="text-base font-medium text-muted-foreground">{tr(next)}</p>
            </div>
          </div>
        ))}
      </Panel>
      <Panel id="apple" open={shown === "apple"}><p className={SAID}>{tr("They are on their way.")}</p></Panel>
    </div>
  );
}
