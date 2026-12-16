import type { UiLang } from "./types";

let current: UiLang = "en";

export function setUiLang(lang: UiLang): void {
  current = lang;
}

export function getUiLang(): UiLang {
  return current;
}

// Short inline translations: t("English text", "Testo italiano").
export function t(en: string, it: string): string {
  return current === "it" ? it : en;
}

export const LANGUAGES: Array<{ id: string; label: string }> = [
  { id: "python", label: "Python" },
  { id: "javascript", label: "JavaScript" },
  { id: "typescript", label: "TypeScript" },
  { id: "ruby", label: "Ruby" },
  { id: "perl", label: "Perl" },
  { id: "php", label: "PHP" },
  { id: "java", label: "Java" },
  { id: "kotlin", label: "Kotlin" },
  { id: "csharp", label: "C#" },
  { id: "swift", label: "Swift" },
  { id: "dart", label: "Dart" },
  { id: "go", label: "Go" },
  { id: "c", label: "C" },
  { id: "cpp", label: "C++" },
  { id: "rust", label: "Rust" },
  { id: "lua", label: "Lua" },
  { id: "r", label: "R" },
  { id: "elixir", label: "Elixir" },
  { id: "shell", label: "Shell" },
];

export function languageLabel(id: string): string {
  return LANGUAGES.find((item) => item.id === id)?.label ?? id;
}
