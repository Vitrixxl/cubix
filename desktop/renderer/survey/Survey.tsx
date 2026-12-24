/**
 * The research survey (/enquete): participants who learned three new cases in Qbix, by repeating them one at a time
 * or by mixing them, report their times during practice and a week later. Written to HTML at build time
 * (desktop/web.ts), then hydrated; the answers go to `POST /api/survey` (api/src/survey.rs). In French only: the study is.
 */
import { useState } from "react";
import { ArrowLeft, Check, Shuffle } from "lucide-react";
import { Logo, Wordmark } from "../logo";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";

type Choice = { value: string; label: string };
const GROUPS: Choice[] = [{ value: "repeat", label: "Répéter (un cas à la fois)" }, { value: "mix", label: "Mélanger (les trois cas au hasard)" }];
const METHODS: Choice[] = [{ value: "cfop", label: "CFOP" }, { value: "roux", label: "Roux" }, { value: "zz", label: "ZZ" }, { value: "other", label: "Autre" }];
const PREFERENCES: Choice[] = [{ value: "repeat", label: "Répéter" }, { value: "mix", label: "Mélanger" }, { value: "none", label: "Sans préférence" }];
const SCALE: Choice[] = ["1", "2", "3", "4", "5", "6", "7"].map((v) => ({ value: v, label: v }));

/** The numbers asked, by key: what the form shows and the bounds api/src/survey.rs checks. */
const NUMBERS = {
  level: { label: "Ta moyenne en 3×3", unit: "s", min: 5, max: 300 },
  months: { label: "Tu cubes depuis", unit: "mois", min: 0, max: 600, integer: true },
  hours: { label: "Entraînement par semaine", unit: "h", min: 0, max: 80 },
  s1: { label: "Séance 1", unit: "s", min: 0.3, max: 30 },
  s2: { label: "Séance 2", unit: "s", min: 0.3, max: 30 },
  s3: { label: "Séance 3", unit: "s", min: 0.3, max: 30 },
  e1: { label: "Erreurs, séance 1", unit: "", min: 0, max: 200, integer: true },
  e2: { label: "Erreurs, séance 2", unit: "", min: 0, max: 200, integer: true },
  e3: { label: "Erreurs, séance 3", unit: "", min: 0, max: 200, integer: true },
  predicted: { label: "Le temps que tu penses faire dans 7 jours", unit: "s", min: 0.3, max: 30 },
  retention: { label: "Temps moyen au test, 7 jours après", unit: "s", min: 0.3, max: 30 },
  retentionErrors: { label: "Erreurs au test", unit: "", min: 0, max: 200, integer: true },
  transfer: { label: "Temps moyen des cas dans une résolution complète", unit: "s", min: 0.3, max: 60 },
} as const;
type NumberKey = keyof typeof NUMBERS;

const parse = (text: string) => (text.trim() === "" ? NaN : Number(text.replace(",", ".").trim()));
const valid = (key: NumberKey, text: string) => {
  const n = parse(text), spec: { min: number; max: number; integer?: boolean } = NUMBERS[key];
  return Number.isFinite(n) && n >= spec.min && n <= spec.max && (!spec.integer || Number.isInteger(n));
};

function Choices({ label, choices, value, onChange }: { label: string; choices: Choice[]; value: string; onChange: (v: string) => void }) {
  return (
    <ToggleGroup aria-label={label} variant="outline" spacing={1} value={value ? [value] : []} onValueChange={(v: string[]) => v[0] && onChange(v[0])} className="flex-wrap">
      {choices.map((c) => <ToggleGroupItem key={c.value} value={c.value}>{c.label}</ToggleGroupItem>)}
    </ToggleGroup>
  );
}

function Section({ step, title, description, children }: { step: number; title: string; description: string; children: React.ReactNode }) {
  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-baseline gap-3"><span className="text-primary tabular-nums">{step}</span>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent><FieldGroup>{children}</FieldGroup></CardContent>
    </Card>
  );
}

export function Survey() {
  const [numbers, setNumbers] = useState<Record<NumberKey, string>>(() => Object.fromEntries(Object.keys(NUMBERS).map((k) => [k, ""])) as Record<NumberKey, string>);
  const [choices, setChoices] = useState({ group: "", method: "", preference: "", confidence: "", difficulty: "" });
  const [revised, setRevised] = useState(false);
  const [consent, setConsent] = useState(false);
  const [comment, setComment] = useState("");
  const [tried, setTried] = useState(false);
  const [state, setState] = useState<"idle" | "sending" | "sent" | "failed">("idle");

  const missing = (Object.keys(NUMBERS) as NumberKey[]).filter((k) => !valid(k, numbers[k]));
  const incomplete = missing.length > 0 || Object.values(choices).some((v) => !v) || !consent;

  const number = (key: NumberKey) => {
    const spec = NUMBERS[key];
    const invalid = tried && !valid(key, numbers[key]);
    return (
      <Field key={key} data-invalid={invalid || undefined}>
        <FieldLabel htmlFor={key}>{spec.label}{spec.unit && <span className="text-muted-foreground">({spec.unit})</span>}</FieldLabel>
        <Input id={key} inputMode="decimal" autoComplete="off" aria-invalid={invalid || undefined} value={numbers[key]} onChange={(e) => setNumbers((n) => ({ ...n, [key]: e.target.value }))} />
      </Field>
    );
  };
  const choice = (key: keyof typeof choices) => (v: string) => setChoices((c) => ({ ...c, [key]: v }));

  async function send() {
    setTried(true);
    if (incomplete) return;
    setState("sending");
    const body = {
      // `/enquete?simulation`: answers filled in to test the study, kept apart as fictitious.
      source: new URLSearchParams(location.search).has("simulation") ? "simulation" : "form",
      ...Object.fromEntries((Object.keys(NUMBERS) as NumberKey[]).map((k) => [k, parse(numbers[k])])),
      group: choices.group, method: choices.method, preference: choices.preference,
      confidence: Number(choices.confidence), difficulty: Number(choices.difficulty),
      revised, comment: comment.trim(),
    };
    try {
      const response = await fetch("/api/survey", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
      setState(response.ok ? "sent" : "failed");
    } catch {
      setState("failed");
    }
  }

  return (
    <div className="flex min-h-svh flex-col bg-background text-foreground" lang="fr">
      <header className="border-b">
        <div className="mx-auto flex w-full max-w-3xl items-center gap-6 px-5 py-4">
          <a href="/" className="flex items-center gap-2 rounded-sm" aria-label="Qbix">
            <Logo size={20} puzzle="333" />
            <Wordmark className="text-lg" />
          </a>
          <span className="text-sm text-muted-foreground">Enquête</span>
        </div>
      </header>
      <main className="mx-auto flex w-full max-w-3xl flex-1 flex-col gap-5 px-5 py-10">
        <div className="mb-3 flex flex-col gap-3">
          <p className="text-sm font-semibold text-primary">Travail de recherche</p>
          <h1 className="text-3xl font-semibold tracking-tight text-balance">Répéter ou mélanger : comment automatiser durablement un algorithme ?</h1>
          <p className="leading-relaxed text-muted-foreground">
            Tu apprends trois cas d'OLL que tu ne connais pas encore, dans l'entraînement de Qbix, en trois séances de 10 minutes sur trois jours.
            Selon ton groupe, tu répètes chaque cas à la suite (12 fois le premier, puis le deuxième, puis le troisième) ou tu les mélanges au hasard.
            Sept jours après la dernière séance, sans les avoir révisés, tu refais un test : chaque cas 5 fois, puis dans 5 résolutions complètes.
            Reporte ici les temps moyens d'exécution que Qbix t'affiche. Tes réponses sont anonymes.
          </p>
        </div>
        {state === "sent" ? (
          <Card>
            <CardHeader>
              <CardTitle className="flex items-center gap-2"><Check className="size-5 text-success" />Merci pour ta participation</CardTitle>
              <CardDescription>Tes réponses sont enregistrées. Les résultats de l'étude seront publiés une fois toutes les réponses reçues.</CardDescription>
            </CardHeader>
          </Card>
        ) : (
          <>
            <Section step={1} title="Ton profil" description="Pour comparer des cubeurs de même niveau.">
              <div className="grid gap-5 sm:grid-cols-3">{number("level")}{number("months")}{number("hours")}</div>
              <Field>
                <FieldLabel>Ta méthode</FieldLabel>
                <Choices label="Ta méthode" choices={METHODS} value={choices.method} onChange={choice("method")} />
              </Field>
            </Section>
            <Section step={2} title="Ton groupe" description="Le groupe t'est attribué au hasard avant la première séance. Garde le même jusqu'au bout.">
              <Field data-invalid={(tried && !choices.group) || undefined}>
                <Choices label="Ton groupe" choices={GROUPS} value={choices.group} onChange={choice("group")} />
                <div>
                  <Button variant="ghost" onClick={() => choice("group")(Math.random() < 0.5 ? "repeat" : "mix")}><Shuffle />Tirer mon groupe au sort</Button>
                </div>
              </Field>
            </Section>
            <Section step={3} title="Pendant l'entraînement" description="Le temps moyen d'exécution des trois cas à la fin de chaque séance, et le nombre d'erreurs (un cas raté ou recommencé).">
              <div className="grid gap-5 sm:grid-cols-3">{number("s1")}{number("s2")}{number("s3")}</div>
              <div className="grid gap-5 sm:grid-cols-3">{number("e1")}{number("e2")}{number("e3")}</div>
            </Section>
            <Section step={4} title="À la fin de la troisième séance" description="Avant de savoir ce que tu feras au test : ce que tu penses avoir retenu.">
              {number("predicted")}
              <Field data-invalid={(tried && !choices.confidence) || undefined}>
                <FieldLabel>À quel point tu te sens sûr de les connaître</FieldLabel>
                <Choices label="Confiance" choices={SCALE} value={choices.confidence} onChange={choice("confidence")} />
                <FieldDescription>1 : pas du tout, 7 : complètement.</FieldDescription>
              </Field>
            </Section>
            <Section step={5} title="Une semaine plus tard" description="Le test, 7 jours après la dernière séance, sans avoir révisé les cas entre-temps.">
              <div className="grid gap-5 sm:grid-cols-2">{number("retention")}{number("retentionErrors")}</div>
              {number("transfer")}
              <Field orientation="horizontal">
                <Checkbox id="revised" checked={revised} onCheckedChange={(v: boolean) => setRevised(v)} />
                <FieldLabel htmlFor="revised">J'ai quand même revu ces cas avant le test</FieldLabel>
              </Field>
            </Section>
            <Section step={6} title="Ton ressenti" description="Ce que tu as pensé de ta façon de t'entraîner.">
              <Field data-invalid={(tried && !choices.difficulty) || undefined}>
                <FieldLabel>Difficulté de l'entraînement</FieldLabel>
                <Choices label="Difficulté" choices={SCALE} value={choices.difficulty} onChange={choice("difficulty")} />
                <FieldDescription>1 : très facile, 7 : très difficile.</FieldDescription>
              </Field>
              <Field data-invalid={(tried && !choices.preference) || undefined}>
                <FieldLabel>La façon que tu choisirais pour apprendre tes prochains cas</FieldLabel>
                <Choices label="Préférence" choices={PREFERENCES} value={choices.preference} onChange={choice("preference")} />
              </Field>
              <Field>
                <FieldLabel htmlFor="comment">Un commentaire (facultatif)</FieldLabel>
                <Textarea id="comment" maxLength={1000} value={comment} onChange={(e) => setComment(e.target.value)} />
              </Field>
            </Section>
            <Card>
              <CardContent className="flex flex-col gap-4">
                <Field orientation="horizontal" data-invalid={(tried && !consent) || undefined}>
                  <Checkbox id="consent" checked={consent} onCheckedChange={(v: boolean) => setConsent(v)} />
                  <FieldLabel htmlFor="consent">J'accepte que mes réponses anonymes servent à ce travail de recherche et soient publiées.</FieldLabel>
                </Field>
                <div className="flex flex-wrap items-center gap-3">
                  <Button onClick={send} disabled={state === "sending"}>{state === "sending" ? "Envoi…" : "Envoyer mes réponses"}</Button>
                  {tried && incomplete && <p className="text-sm text-destructive">Il manque des réponses, ou certaines sortent des valeurs possibles.</p>}
                  {state === "failed" && <p className="text-sm text-destructive">L'envoi a échoué. Réessaie dans un instant.</p>}
                </div>
              </CardContent>
            </Card>
          </>
        )}
      </main>
      <footer className="border-t">
        <div className="mx-auto flex w-full max-w-3xl items-center px-5 py-6 text-sm">
          <a href="/timer?puzzle=333" className="flex items-center gap-2 rounded-sm text-muted-foreground hover:text-foreground">
            <ArrowLeft className="size-4" />
            Retour à Qbix
          </a>
        </div>
      </footer>
    </div>
  );
}
