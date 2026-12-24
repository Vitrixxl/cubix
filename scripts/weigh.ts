/**
 * What goes over the network, in bytes really sent, headers and compression included: a proxy in front of a server,
 * which counts each connection's and each request's, both ways, and can play a slow line.
 *
 *   bun scripts/weigh.ts 47200 127.0.0.1:47130 [--kbps 400] [--rtt 300] [--tls]
 *
 * `--rtt`: milliseconds there and back; `--tls`: a TLS 1.3 handshake's round trip and certificates at each connection,
 * as in production. GET /__weigh answers what went by since the last time it was asked, and starts again from nothing.
 */
import { connect, createServer, type Socket } from "node:net";

const [port, target = ""] = process.argv.slice(2);
const option = (name: string) => { const i = process.argv.indexOf(name); return i < 0 ? 0 : Number(process.argv[i + 1]); };
const kbps = option("--kbps"), rtt = option("--rtt"), tls = process.argv.includes("--tls");
const [host, remote] = target.split(":");
if (!port || !remote) throw new Error("bun scripts/weigh.ts <port> <host:port> [--kbps 400] [--rtt 300] [--tls]");

/** What a TLS 1.3 handshake with the production server weighs: up, down (`openssl s_client -groups X25519`, December 2026). */
const HANDSHAKE = [325, 3769] as const;
interface Request { connection: number; name: string; up: number; down: number }
let requests: Request[] = [], connections = 0, opened = 0, first = 0, last = 0;

/** One way of the line, shared by every connection: a chunk leaves once those before it have gone, and takes half a round trip. */
const line = () => {
  let free = 0;
  return (bytes: number, then: () => void) => {
    if (!kbps && !rtt) return then();
    const now = performance.now();
    free = Math.max(free, now) + (kbps ? (bytes * 8) / kbps : 0);
    setTimeout(then, free + rtt / 2 - now);
  };
};
const up = line(), down = line();

createServer((client: Socket) => {
  const id = ++opened;
  let current: Request | undefined, own = false;
  const waiting: Buffer[] = [];
  let server: Socket | undefined;
  const send = (chunk: Buffer) => (server ? server.write(chunk) : waiting.push(chunk));
  const count = (chunk: Buffer, way: "up" | "down") => {
    last = performance.now();
    first ||= last;
    if (current) current[way] += chunk.length;
  };
  // The connection itself: TCP's round trip, then TLS's.
  const greet = () => {
    server = connect(Number(remote), host);
    server.on("data", (chunk) => { count(chunk, "down"); down(chunk.length, () => { last = performance.now(); client.write(chunk); }); });
    server.on("close", () => down(0, () => client.end()));
    server.on("error", () => client.destroy());
    for (const chunk of waiting.splice(0)) server.write(chunk);
  };
  let begun = false;
  client.on("data", (chunk) => {
    const head = /^(GET|HEAD|POST|PUT|PATCH|DELETE) (\S+) HTTP/.exec(chunk.subarray(0, 2000).toString("latin1"));
    if (head?.[2] === "/__weigh") {
      const body = JSON.stringify({ connections, requests, ms: Math.round(last - first), tls: tls ? HANDSHAKE : [0, 0] });
      (requests = []), (connections = 0), (first = last = 0), (own = true);
      return void client.end(`HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: ${Buffer.byteLength(body)}\r\nconnection: close\r\n\r\n${body}`);
    }
    if (!begun) {
      (begun = true), connections++;
      first ||= performance.now();
      const start = () => up(0, () => down(0, greet));
      if (tls) up(HANDSHAKE[0], () => down(HANDSHAKE[1], start));
      else start();
    }
    if (head) requests.push((current = { connection: id, name: `${head[1]} ${head[2]}`, up: 0, down: 0 }));
    count(chunk, "up");
    up(chunk.length, () => send(chunk));
  });
  client.on("close", () => own || up(0, () => server?.end()));
  client.on("error", () => server?.destroy());
}).listen(Number(port), "127.0.0.1");
