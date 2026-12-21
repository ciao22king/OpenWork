// Declared app arguments ([[args]] in openwork.toml), as recorded in
// the wrapper and reported by `ow info --json`. The Launcher renders
// a form from these specs before running an app that declares them;
// this module is the pure logic (parse, initial values, validation,
// CLI tokens) so it can be tested without the DOM.

export type ArgKind = "string" | "number" | "bool" | "choice" | "file" | "dir";

export interface ArgSpec {
  name: string;
  type: ArgKind;
  label: string;
  default: string | number | boolean | null;
  required: boolean;
  choices: string[];
  help: string;
}

const KINDS: ArgKind[] = ["string", "number", "bool", "choice", "file", "dir"];

/** Parse the `arguments` array of `ow info --json` output. Anything
 * malformed yields no specs, so the app simply runs as before. */
export function parseArgSpecs(infoJson: string): ArgSpec[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(infoJson);
  } catch {
    return [];
  }
  if (typeof parsed !== "object" || parsed === null) return [];
  const list = (parsed as { arguments?: unknown }).arguments;
  if (!Array.isArray(list)) return [];
  const specs: ArgSpec[] = [];
  for (const item of list) {
    if (typeof item !== "object" || item === null) continue;
    const raw = item as Record<string, unknown>;
    const name = typeof raw.name === "string" ? raw.name : "";
    const type = KINDS.includes(raw.type as ArgKind) ? (raw.type as ArgKind) : "string";
    if (!name) continue;
    specs.push({
      name,
      type,
      label: typeof raw.label === "string" && raw.label ? raw.label : name,
      default:
        typeof raw.default === "string" ||
        typeof raw.default === "number" ||
        typeof raw.default === "boolean"
          ? raw.default
          : null,
      required: raw.required === true,
      choices: Array.isArray(raw.choices)
        ? raw.choices.filter((choice): choice is string => typeof choice === "string")
        : [],
      help: typeof raw.help === "string" ? raw.help : "",
    });
  }
  return specs;
}

/** Find the info JSON line in streamed `ow info --json` output. */
export function extractInfoJson(lines: string[]): string | null {
  for (let index = lines.length - 1; index >= 0; index -= 1) {
    const line = lines[index].trim();
    if (line.startsWith("{") && line.includes('"arguments"')) return line;
  }
  return null;
}

/** Initial form values: remembered per app first, then the declared
 * default, then empty/false. Values are strings; booleans use
 * "true"/"false" so one record type covers every field. */
export function initialValues(
  specs: ArgSpec[],
  remembered: Record<string, string> | undefined,
): Record<string, string> {
  const values: Record<string, string> = {};
  for (const spec of specs) {
    const kept = remembered?.[spec.name];
    if (kept !== undefined) {
      values[spec.name] = kept;
    } else if (spec.default !== null) {
      values[spec.name] = String(spec.default);
    } else {
      values[spec.name] = spec.type === "bool" ? "false" : "";
    }
  }
  return values;
}

/** Validate form values; returns one message per bad field. */
export function validateValues(
  specs: ArgSpec[],
  values: Record<string, string>,
): Record<string, string> {
  const errors: Record<string, string> = {};
  for (const spec of specs) {
    const value = (values[spec.name] ?? "").trim();
    if (!value) {
      if (spec.required) errors[spec.name] = "required";
      continue;
    }
    if (spec.type === "number" && !Number.isFinite(Number(value))) {
      errors[spec.name] = "number";
    }
    if (spec.type === "choice" && !spec.choices.includes(value)) {
      errors[spec.name] = "choice";
    }
  }
  return errors;
}

/** The tokens after `--` for `ow run`: booleans as --flag/--no-flag,
 * everything else as --name value; empty optional fields are left
 * out so the declared default applies. */
export function buildArgTokens(
  specs: ArgSpec[],
  values: Record<string, string>,
): string[] {
  const tokens: string[] = [];
  for (const spec of specs) {
    const value = (values[spec.name] ?? "").trim();
    if (spec.type === "bool") {
      tokens.push(value === "true" ? `--${spec.name}` : `--no-${spec.name}`);
    } else if (value) {
      tokens.push(`--${spec.name}`, value);
    }
  }
  return tokens;
}
