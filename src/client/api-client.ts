import { puzzleId, type PuzzleInput, type PracticeFilter, type PuzzleId, type SolveMode, type ScrambleType, type CubeSize } from "../shared/puzzles";
import type { AuthDto, UserDto, CaseDto, SetDto, CaseStatsDto, CaseHistoryDto, SessionDto, SessionMode, SolveDto, Penalty, LearnedCaseDto, LearningGroupOrderDto } from "../shared/types";
import type { JourneyEntryDto } from "./lib/journey";
import type { WcaReturn } from "./lib/wcaAuth";

export class ApiError extends Error {
  constructor(public status: number, message: string) { super(message); }
}
export interface AddSolveBody { puzzle?: PuzzleId; solveMode?: SolveMode; scrambleType?: ScrambleType; cubeSize?: CubeSize; sessionId?: number | null; caseId?: string | null; timeMs: number; penalty?: Penalty; scramble?: string | null; comment?: string | null; solution?: string | null; /** Blindfolded: the memorisation, within `timeMs`. */ memoMs?: number; /** Timed in phases: see `SolveDto.splits`. */ splits?: number[];
  /** Fewest Moves: the move count of `solution`, the solution written. */ moves?: number;
  /** Multi-Blind: the cubes solved out of those attempted. */ cubesSolved?: number; cubesAttempted?: number }
export interface SyncPage { changes: { kind: "sessions" | "solves" | "learned_cases" | "learning_group_orders" | "personal_entries"; id: number; value: SessionDto | SolveDto | LearnedCaseDto | LearningGroupOrderDto | JourneyEntryDto | null }[]; cursor: number; more: boolean }
export interface SyncOperation { id: string; method: string; path: string; body: unknown; createdAt?: string }
export interface SyncResult { results: { id: string; value: SessionDto | SolveDto | LearnedCaseDto | LearningGroupOrderDto | JourneyEntryDto | null }[] }
/** What goes up the app's socket (api/src/live.rs): `auth` first, then any channel's messages (src/client/live.ts). */
type LiveInput = { channel: "live"; type: "auth"; token?: string; after?: number } | { channel: string; type: string; [key: string]: unknown };
/** What comes down: `ready` (with the account and its practice cursor, if it has one), the sync's own messages, and
 * the other channels' (`coaching`, `social`, `duel`, `match`). */
export type LiveOutput = { channel: "live"; type: "ready"; cursor?: number; user: UserDto | null }
  | ({ channel: "sync"; type: "changes"; after: number } & SyncPage)
  | { channel: "sync"; type: "result"; requestId: string; value?: unknown; error?: string; status?: number }
  | { channel: "coaching" | "social" | "duel" | "match"; type: string; [key: string]: any };
type LiveEvents = { open: Event; message: { data: LiveOutput }; close: CloseEvent; error: Event };

const practiceQuery = (puzzle: PuzzleInput, filter: PracticeFilter = {}) => new URLSearchParams({ puzzle: puzzleId(puzzle), solveMode: filter.solveMode ?? "standard", ...(filter.scrambleType ? {scrambleType: filter.scrambleType} : {}) }).toString();
/** Shared HTTP/WebSocket client; the server owns persistence and auth. */
export function createApiClient(origin: string, options: { getToken: () => string | null; onSessionExpired?: () => void }) {
  const base = origin.replace(/\/$/, "") + "/api";
  async function request<T>(path: string, method = "GET", body?: unknown, signal?: AbortSignal, auth = false): Promise<T> {
    const token = options.getToken();
    const response = await fetch(base + path, {
      method, signal: signal ?? AbortSignal.timeout(10000),
      headers: { ...(token ? { authorization: `Bearer ${token}` } : {}), ...(body === undefined ? {} : { "content-type": "application/json" }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const value = await response.json();
    if (!response.ok) {
      if (response.status === 401 && !auth) options.onSessionExpired?.();
      throw new ApiError(response.status, typeof value?.error === "string" ? value.error : "Something went wrong. Please try again.");
    }
    return value as T;
  }
  return {
    syncPull: (after: number) => request<SyncPage>(`/sync?after=${after}&learningGroups=1&journey=1`),
    syncPush: (operations: SyncOperation[]) => request<SyncResult>("/sync", "POST", { operations }),
    setLearningGroupOrder: (track: LearningGroupOrderDto["track"], groups: string[]) => request<LearningGroupOrderDto>("/learning-group-order", "PUT", { track, groups }),
    learnedCases: () => request<string[]>("/learned"),
    /** The account and everything it holds, for good. */
    deleteAccount: () => request<{ ok: true }>("/account/delete", "POST", {}, undefined, true),
    /** The account's new username: 3–24 letters, numbers or underscores, no other account's. */
    setUsername: (username: string) => request<{ user: UserDto }>("/account/username", "POST", { username }),
    setLearned: (caseId: string, learned: boolean, algs?: string[], stage?: number) => request<LearnedCaseDto>("/learned", "PUT", { caseId, learned, ...(algs?.length ? { algs } : {}), ...(stage ? { stage } : {}) }),
    algorithmChoices: (caseIds: string[]) => request<Record<string, { total: number; algs: Record<string, number> }>>(`/algorithm-choices?cases=${caseIds.map(encodeURIComponent).join(",")}`),
    /** The app's socket (owned by src/client/live.ts): incremental account sync over it, durable uploads falling back
     * to HTTP after a disconnection, and every other live channel. */
    connectLive: () => {
      const ws = new WebSocket(base.replace(/^http/, "ws") + "/live");
      const pending = new Map<string, { resolve: (value: any) => void; reject: (error: Error) => void; timer: ReturnType<typeof setTimeout> }>();
      const rpc = <T>(type: "push" | "pull", body: object): Promise<T> => new Promise((resolve, reject) => {
        if (ws.readyState !== WebSocket.OPEN) { reject(new TypeError("Connection closed")); return; }
        const requestId = crypto.randomUUID();
        const timer = setTimeout(() => { pending.delete(requestId); reject(new TypeError("Synchronization timed out")); ws.close(); }, 15000);
        pending.set(requestId, { resolve, reject, timer });
        try { ws.send(JSON.stringify({ channel: "sync", type, requestId, ...body })); }
        catch (error) { clearTimeout(timer); pending.delete(requestId); reject(error); }
      });
      // Each message is parsed once, for the synchronization's answers and for the listeners (`on`).
      const listeners: ((data: LiveOutput) => void)[] = [];
      ws.addEventListener("message", event => {
        let data: LiveOutput;
        try { data = JSON.parse(String(event.data)); } catch { return; }
        if (data.channel === "sync" && data.type === "result") {
          const job = pending.get(data.requestId);
          if (job) {
            clearTimeout(job.timer); pending.delete(data.requestId);
            if (data.error) job.reject(new ApiError(data.status ?? 500, data.error)); else job.resolve(data.value);
          }
        }
        for (const listener of listeners) listener(data);
      });
      ws.addEventListener("close", () => {
        for (const job of pending.values()) { clearTimeout(job.timer); job.reject(new TypeError("Connection closed")); }
        pending.clear();
      });
      return {
        ws,
        syncPull: (after: number) => rpc<SyncPage>("pull", { after }),
        syncPush: (operations: SyncOperation[]) => rpc<SyncResult>("push", { operations }),
        send: (message: LiveInput) => ws.send(JSON.stringify(message)),
        close: () => ws.close(),
        on<T extends keyof LiveEvents>(type: T, listener: (event: LiveEvents[T]) => void) {
          if (type === "message") listeners.push(data => listener({ data } as LiveEvents[T]));
          else ws.addEventListener(type, event => listener(event as LiveEvents[T]));
        },
      };
    },
    me: () => request<UserDto>("/auth/me", "GET", undefined, undefined, true),
    /** Google's client ID (null: no Google sign-in), whether the WCA's sign-in is set up, and whether the dev sign-in is open (dev and test servers). */
    authConfig: () => request<{ google: string | null; wca?: boolean; dev: boolean }>("/auth/config", "GET", undefined, undefined, true),
    /** Signs in with Google's ID token (the `credential` of Google Identity Services), creating the account the first time. */
    google: (credential: string) => request<AuthDto>("/auth/google", "POST", { credential }, undefined, true),
    /** The WCA's sign-in page (`link`: for the account signed in), the WCA sending the browser back to `back` on `origin` (lib/wcaAuth.ts). */
    wcaStart: (body: { origin: string; back: string; link: boolean; nonce: string }) => request<{ url: string }>("/auth/wca/start", "POST", body, undefined, true),
    /** What the WCA's sign-in came back with: a session, or the WCA ID it linked to the account. */
    wcaFinish: (back: WcaReturn) => request<AuthDto | { user: UserDto; wcaId: string | null }>("/auth/wca/finish", "POST", back, undefined, true),
    /** Signs into any username, created if missing: dev and test servers only (a 404 elsewhere). */
    devLogin: (username: string) => request<AuthDto>("/auth/dev", "POST", { username }, undefined, true),
    logout: () => request<{ ok: boolean }>("/auth/logout", "POST", undefined, undefined, true),
    sets: (cubeSize: PuzzleInput = 3, signal?: AbortSignal) => request<SetDto[]>(`/sets?${practiceQuery(cubeSize)}`, "GET", undefined, signal),
    cases: (cubeSize: PuzzleInput = 3, signal?: AbortSignal) => request<CaseDto[]>(`/cases?${practiceQuery(cubeSize)}`, "GET", undefined, signal),
    stats: (cubeSize: PuzzleInput = 3, filter: PracticeFilter = {}) => request<CaseStatsDto[]>(`/stats?${practiceQuery(cubeSize, filter)}`),
    caseHistory: (caseId: string, filter: PracticeFilter = {}) => request<CaseHistoryDto>(`/cases/${encodeURIComponent(caseId)}/stats?${practiceQuery(3,filter)}`),
    createSession: (mode: SessionMode, caseIds: string[] = [], cubeSize: PuzzleInput = 3, filter: PracticeFilter = {}) => request<SessionDto>("/sessions", "POST", { mode, caseIds, puzzle: puzzleId(cubeSize), ...filter }),
    solves: (mode: SessionMode, limit = 500, cubeSize: PuzzleInput = 3, filter: PracticeFilter = {}) => request<SolveDto[]>(`/solves?mode=${mode}&limit=${limit}&${practiceQuery(cubeSize, filter)}`),
    addSolve: (body: AddSolveBody) => request<SolveDto>("/solves", "POST", body),
    deleteSolve: (id: number) => request<SolveDto>(`/solves/${id}`, "DELETE"),
    setPenalty: (id: number, penalty: Penalty) => request<SolveDto>(`/solves/${id}`, "PATCH", { penalty }),
    /** An empty or null comment clears the note. */
    setComment: (id: number, comment: string | null) => request<SolveDto>(`/solves/${id}`, "PATCH", { comment }),
    /** The turns of a solve, as written by hand (see `lib/solution`); null clears them. */
    setSolution: (id: number, solution: string | null) => request<SolveDto>(`/solves/${id}`, "PATCH", { solution }),
    /** The WCA's rankings, records, competitions and people through the API (api/src/wca.rs; paths in lib/wca.ts). A first read of a region's records gathers many files: up to 30 seconds. */
    wca: <T,>(path: string) => request<T>(`/wca/${path}`, "GET", undefined, AbortSignal.timeout(30000)).catch((error) => {
      // Out of time or unreachable: said as the API says it.
      throw error instanceof ApiError ? error : new Error("The WCA cannot be reached.");
    }),
    /** The token of the link that shares a solve, made on the first call. */
    shareSolve: (id: number) => request<{ token: string }>(`/solves/${id}/share`, "POST"),
  };
}
