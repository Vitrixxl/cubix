/**
 * The page's language picker: the app's own (base.tsx), drawn closed here until it is opened. Its code is fetched as it is
 * pointed at or focused, and takes over, its list open, once pressed.
 */
import { useState } from "react";
import { clsx as cn } from "cn/lite";
import { ChevronDown } from "lucide-react";
import { useLanguage } from "../language";
import { LANGUAGES, tr } from "../../../src/client/i18n";

const picker = () => import("./picker");
const fetchAhead = () => void picker();

export function LanguagePicker({ className }: { className: string }) {
  const current = useLanguage(), [opened, open] = useState<Awaited<ReturnType<typeof picker>>>();
  if (opened) return <opened.default defaultOpen className={cn("btn w-auto rounded-full border-0 text-base", className)} />;
  return (
    <button type="button" aria-label={tr("Language")} aria-haspopup="listbox" aria-expanded={false} data-action="language" onPointerEnter={fetchAhead} onFocus={fetchAhead} onClick={() => void picker().then(open)} className={cn("btn flex items-center justify-between gap-1.5 rounded-full py-2 pr-2.5 pl-3 text-base font-semibold whitespace-nowrap select-none", className)}>
      {LANGUAGES.find((l) => l.id === current)!.name}
      <ChevronDown className="size-4 text-muted-foreground" aria-hidden="true" />
    </button>
  );
}
