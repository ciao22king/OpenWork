# Feature status matrix

This page is the public truth table. If release notes, screenshots or
social posts disagree with it, this page wins and the other text is a bug.

| Feature | Status | Where | Honest limit |
| --- | --- | --- | --- |
| `.ow` single-file apps | Beta | CLI + Launcher | Pre-1.0 formats can change |
| OWSAP quarantine | Beta | CLI + Launcher Quarantine view | Strong sandbox enforced on Linux (bubblewrap + seccomp); brokered elsewhere |
| In-file identity signing | Beta | CLI | Uses system `ssh-keygen -Y`; not OS code signing |
| OWToO translation, 19 languages | Beta | CLI `ow translate` + Launcher OWToO view | Declared line-oriented subsets; unsupported lines block by default |
| Portable runtime manifests | Preview | CLI | Detects runtimes; does not bundle or download them |
| Lint and profile | Preview | CLI | Static reports, not a full analyzer/profiler |
| GUI from typed args | Preview | CLI HTML + Launcher forms | Not native accessible widgets everywhere |
| Registry | Local preview | CLI | Local index only, no hosted store service |
| Sync | Local preview | CLI | Export/import files, no cloud sync |
| Policy checks | Preview | CLI | Local policy evaluation |
| Plugins | Preview | CLI | Manifest listing only, code is not executed |
| Payments | Inactive | CLI declares it | No payment processing |
| Launcher | Beta | Windows/macOS/Linux/Android packages | Unsigned OS builds can trigger SmartScreen/Gatekeeper |
| VS Code extension + LSP | Beta | Marketplace + CLI | Extension and CLI versions can differ |
| F-Droid / Flathub / Snap / AUR | Pending | Packaging in repo | Not published until each store accepts a build |

## What OpenWork does not do yet

- It does not make unsigned Windows/macOS binaries trusted by the OS.
- It does not provide a hosted app store, cloud sync or payments.
- It does not translate arbitrary projects or libraries with OWToO; only
  the declared subsets, with measured coverage.
- It does not claim a kernel sandbox outside Linux strong mode.
- It does not replace native GUI toolkits yet.

Every limit above has a phase in Roadmap 2 or a workaround in the linked
docs. A feature moves from preview to beta only with tests, docs and a
real user path in the Launcher or CLI named here.
