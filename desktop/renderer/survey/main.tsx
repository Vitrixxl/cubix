/** The research survey in the browser: written in French at build time (desktop/web.ts), React takes it over. */
import "../globals.css";
import { hydrateRoot } from "react-dom/client";
import { Survey } from "./Survey";

hydrateRoot(document.getElementById("root")!, <Survey />);
