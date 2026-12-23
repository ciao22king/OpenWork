# OpenWork platform roadmap status

Honest staged status. A command existing does not claim the full XL
phase is finished; levels and coverage are declared in output.

| Phase | Shipped slice | Declared limit |
|---|---|---|
| 1 OWSAP Core | quarantine worker, restart/backoff, output+memory quotas, orphan recovery, audit, ps/inspect/logs/kill | brokered off Linux; see phase 4 |
| 2 Identity | keygen/sign/verify in-file, key rotation with archived keys, explicit publisher trust by fingerprint, migrate metadata | ssh-keygen system tool; no central publisher directory |
| 3 Portable | portable manifest v2 (detected runtime path/version/arch, requirement verdicts) + runtime doctor (`--require python>=3.10`) | no bundled runtimes yet |
| 4 Sandbox | strong sandbox wired into `ow run --quarantine` (Linux bubblewrap + seccomp denylist on x86_64/aarch64, macOS sandbox-exec SBPL), live-probed before it is claimed; Windows job object for brokered tree cleanup/limits; `ow sandbox` reports enforced level, mechanism, seccomp/Landlock detection + reason, policy minimum enforced | Landlock detected, not enforced; seccomp is a denylist; macOS/Windows code not exercised on that hardware yet; no cgroups; firejail detected, not wired |
| 5 Language 2.0 | lint strict checks | no new syntax in this slice |
| 5.5 OWToO | Python/JS/Go, then Ruby/Lua/PHP subsets | coverage measured, unsupported blocks |
| 6 DevTools | profile report | no breakpoint debugger yet |
| 7 GUI | interactive HTML form preview from ui declarations, with validation and downloadable command/args JSON | preview, not native widgets; the app does not run in the browser |
| 8 Registry | local registry publish/search/list/index/verify, size limits, SHA-256 index hashes, duplicate/conflict rules | local index, no hosted store |
| 9 Connected | sync export/import/verify with SHA-256 manifest (v1 FNV bundles still import), size/count/depth limits, conflict preflight, no symlink following | file based, no cloud sync; manifest is not a signature |
| 10 Policy | policy file check | local policy only |
| 11 Everywhere | plugin listing, payments declared inactive | no real payments |
| 12 Stability | stability report | pre-1.0 API may change |
