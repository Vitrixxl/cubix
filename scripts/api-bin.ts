import { resolve } from "node:path";

/** The API's program: the one `bun run build:api` leaves, unless `CUBIX_API_BIN` names another. */
export const API_BIN = resolve(process.env.CUBIX_API_BIN ?? "api/target/debug/cubix-api");
