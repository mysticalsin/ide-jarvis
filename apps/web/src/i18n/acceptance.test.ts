import { en, pt } from "./catalog.ts";
import {
  applyLocale,
  catalogKeysMatch,
  localeSwitchHref,
  lookup,
  resolveLocale,
  translate,
} from "./locale.ts";

let failed = 0;

function check(name: string, ok: boolean, detail = ""): void {
  if (!ok) {
    failed += 1;
    console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
    return;
  }
  console.log(`PASS ${name}`);
}

check("en and pt catalogs have the same keys", catalogKeysMatch());

check("English board title stays Board", translate("en", "page.board") === "Board");

check("Portuguese board title is Quadro", translate("pt", "page.board") === "Quadro");

check(
  "English home title stays Jarvis editor benchmark",
  translate("en", "home.title") === "Jarvis editor benchmark",
);

check(
  "Portuguese home title is translated",
  translate("pt", "home.title") === "Benchmark do editor Jarvis" &&
    translate("pt", "home.title") !== translate("en", "home.title"),
);

check(
  "English editor status stays Opening the file…",
  en["editor.opening"] === "Opening the file…" && en["editor.loading"] === "Loading editor…",
);

check(
  "Portuguese editor status is translated",
  pt["editor.opening"] === "Abrindo o arquivo…" && pt["editor.loading"] === "Carregando o editor…",
);

check("English control rail stays Control Room", translate("en", "mode.control") === "Control Room");

check(
  "Portuguese control rail is translated",
  translate("pt", "mode.control") === "Sala de controle" && translate("pt", "mode.control") !== translate("en", "mode.control"),
);

check(
  "English work and editor groups stay Work and Editors",
  translate("en", "shell.work") === "Work" && translate("en", "shell.editors") === "Editors",
);

check(
  "product names stay untranslated",
  pt["shell.brand"] === "Jarvis" &&
    pt["mode.codemirror"] === "CodeMirror 6" &&
    pt["mode.monaco"] === "Monaco" &&
    pt["locale.en"] === "EN" &&
    pt["locale.pt"] === "PT",
);

check(
  "Portuguese chrome differs from English",
  pt["mode.board"] !== en["mode.board"] &&
    pt["shell.language"] !== en["shell.language"] &&
    pt["home.lead"] !== en["home.lead"],
);

check("unknown locale falls back to English", resolveLocale("", "fr") === "en");

check(
  "invalid lang query falls back to English and ignores stored Portuguese",
  resolveLocale("?lang=zz", "pt") === "en",
);

check("lang=pt selects Portuguese", resolveLocale("?lang=pt", "en") === "pt");

check(
  "lang=en selects English over a stored Portuguese locale",
  resolveLocale("?project=jarvis&lang=en", "pt") === "en",
);

check(
  "a stored Portuguese locale applies when the query is empty",
  resolveLocale("?project=jarvis", "pt") === "pt",
);

check("an empty stored value falls back to English", resolveLocale("", null) === "en" && resolveLocale("", "") === "en");

check(
  "English mode links stay unchanged",
  applyLocale("/", "en") === "/" &&
    applyLocale("/board", "en") === "/board" &&
    applyLocale("/factory?project=jarvis", "en") === "/factory?project=jarvis" &&
    applyLocale("/universe?universe=1", "en") === "/universe?universe=1",
);

check(
  "Portuguese mode links add lang=pt and keep the project",
  applyLocale("/board", "pt") === "/board?lang=pt" &&
    applyLocale("/factory?project=jarvis", "pt") === "/factory?project=jarvis&lang=pt" &&
    applyLocale("/universe?universe=1", "pt") === "/universe?universe=1&lang=pt",
);

check(
  "locale switch href preserves the project and replaces lang",
  localeSwitchHref("/board", "?project=jarvis", "pt") === "/board?project=jarvis&lang=pt" &&
    localeSwitchHref("/board", "?lang=pt&project=jarvis", "en") === "/board?lang=en&project=jarvis",
);

check(
  "an empty Portuguese string falls back to English",
  lookup("pt", "page.board", { en, pt: { ...pt, "page.board": "" } }) === "Board",
);

if (failed > 0) {
  throw new Error(`${failed} i18n acceptance checks failed`);
}
