import { useSyncExternalStore } from "react";
import { language, onLanguage } from "../../src/client/i18n";

/** The language in use: a component reading it is drawn again when it changes. */
export const useLanguage = () => useSyncExternalStore(onLanguage, language, language);
