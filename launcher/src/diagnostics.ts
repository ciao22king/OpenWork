// Roadmap 2, phases 1-2: onboarding diagnostics, accessibility
// preferences and the published performance/cache budgets.
//
// Everything here is pure and UI-free so it can be unit-tested without a
// DOM. User-visible strings stay in main.ts through t(en, it); this module
// only returns stable codes and numbers. The budgets below are the single
// source of truth mirrored by docs/performance.md.

export interface AccessibilityPrefs {
  reducedMotion: boolean;
  contrastMore: boolean;
  forcedColors: boolean;
}

type MatchMedia = (query: string) => { matches: boolean };

/** Read the OS/browser accessibility preferences, safely. */
export function accessibilityPrefs(matchMedia?: MatchMedia): AccessibilityPrefs {
  const query: MatchMedia =
    matchMedia ??
    (typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia.bind(window)
      : () => ({ matches: false }));
  const matches = (q: string): boolean => {
    try {
      return query(q).matches === true;
    } catch {
      return false;
    }
  };
  return {
    reducedMotion: matches("(prefers-reduced-motion: reduce)"),
    contrastMore: matches("(prefers-contrast: more)"),
    forcedColors: matches("(forced-colors: active)"),
  };
}

export interface OnboardingProgress {
  /** 1-based step for aria-valuenow / "Step X of Y" labels. */
  current: number;
  total: number;
  /** 0-100, for a progress bar width. */
  percent: number;
}

export function onboardingProgress(step: number, total: number): OnboardingProgress {
  const safeTotal = Math.max(1, Math.floor(total) || 1);
  const current = Math.min(safeTotal, Math.max(1, Math.floor(step) + 1 || 1));
  return { current, total: safeTotal, percent: Math.round((current / safeTotal) * 100) };
}

export type DiagnosticLevel = "ok" | "warn" | "blocked";
export type DiagnosticCode =
  | "checking"
  | "cli-missing"
  | "tools-missing"
  | "no-projects-folder"
  | "ready";

export interface DiagnosticSummary {
  level: DiagnosticLevel;
  code: DiagnosticCode;
  missingTools: number;
}

/**
 * One guided-diagnostics verdict for onboarding / Environment.
 * Blocked only when the ow CLI itself is missing; missing optional
 * language tools or a projects folder are warnings the user may skip.
 */
export function diagnosticSummary(input: {
  checked: boolean;
  cliInstalled: boolean;
  missingTools: number;
  projectsDir: string;
}): DiagnosticSummary {
  const missingTools = Math.max(0, Math.floor(input.missingTools) || 0);
  if (!input.checked) return { level: "warn", code: "checking", missingTools };
  if (!input.cliInstalled) return { level: "blocked", code: "cli-missing", missingTools };
  if (missingTools > 0) return { level: "warn", code: "tools-missing", missingTools };
  if (!input.projectsDir.trim()) return { level: "warn", code: "no-projects-folder", missingTools };
  return { level: "ok", code: "ready", missingTools };
}

// --- Phase 2: published budgets (docs/performance.md) ---

/** Soft cache budget: warn at 80%, over budget above 100%. */
export const CACHE_BUDGET_BYTES = 2 * 1024 * 1024 * 1024;
export const CACHE_WARN_RATIO = 0.8;

export interface CacheBudget {
  level: DiagnosticLevel;
  /** Size as a percentage of the budget, rounded, may exceed 100. */
  percent: number;
  /** Bytes left before the budget, 0 when over. */
  headroomBytes: number;
}

/**
 * Evaluate a cache size (as reported by `ow doctor`) against the budget.
 * This never deletes anything: cleanup stays explicit via `ow clean`
 * (`ow clean --dry-run` only lists), per the phase-2 acceptance rule
 * "cache does not grow without limit or consent".
 */
export function evaluateCacheBudget(
  sizeBytes: number,
  budgetBytes: number = CACHE_BUDGET_BYTES,
): CacheBudget {
  const size = Math.max(0, sizeBytes || 0);
  const budget = Math.max(1, budgetBytes || CACHE_BUDGET_BYTES);
  const ratio = size / budget;
  return {
    level: ratio > 1 ? "blocked" : ratio >= CACHE_WARN_RATIO ? "warn" : "ok",
    percent: Math.round(ratio * 100),
    headroomBytes: Math.max(0, budget - size),
  };
}

/** Targets on modest hardware; measured, not yet CI-enforced. */
export const PERFORMANCE_BUDGETS = {
  launcherColdStartMs: 2000,
  launcherIdleMemoryMb: 200,
  owAppColdStartMs: 1000,
  cacheBudgetBytes: CACHE_BUDGET_BYTES,
} as const;
