# Performance and cache budgets

Roadmap 2, phase 2 (Fast, Light & Reliable): OpenWork should feel native
on modest hardware and weak connections. This page publishes the budgets.
The numbers are targets measured on modest hardware, not yet enforced in
CI; when a budget is missed, that is a bug to file, not a number to edit
quietly. The same values live in code in `launcher/src/diagnostics.ts`
(`PERFORMANCE_BUDGETS`, `CACHE_BUDGET_BYTES`) so UI and docs cannot drift.

| Budget | Target | How to check today |
| --- | --- | --- |
| Launcher cold start | 2 s to interactive | Time from launch to the Home view on the reference machine |
| Launcher idle memory | 200 MB | OS task manager / `ps` after Home settles |
| `.ow` app cold start | 1 s for a hello-size app | `time ow run examples/hello.ow` (or a Store demo) |
| Dependency cache | 2 GiB soft budget, warn at 80% | `ow doctor` reports cache location, environment count and size |

## Cache rules

- The cache is per user and per machine, under the system temporary
  folder (`openwork-<user>`) or `OW_CACHE_DIR`; see
  [dependencies.md](dependencies.md) for layout and invalidation.
- Environments unused for 90 days are removed opportunistically.
- Nothing else is deleted automatically. `ow clean --dry-run` only lists
  what would go; `ow clean` removes it and the next run rebuilds it.
  The Launcher Environment view states the budget and these commands.
- `evaluateCacheBudget` in `launcher/src/diagnostics.ts` classifies a
  size from `ow doctor` as ok / warn (at or above 80%) / over budget.
  Wiring that verdict into the Environment view needs the doctor size in
  the Launcher status payload; that is the next phase-2 slice, and until
  then the budget is advisory, not enforced.

## Offline and low bandwidth

- The Store falls back to the bundled local catalog with a
  **Local catalog** badge when the online index cannot be fetched.
- `ow run --offline` reuses a prepared environment and never downloads;
  see [dependencies.md](dependencies.md).

## Not done yet

Delta updates, gradual rollout, crash/session recovery and CI
performance-regression checks are later phase-2 slices. This page is
updated when each lands; [status.md](status.md) stays the public truth
table.
