# Roadmap 2: phases 7-12 status

Roadmap 2 asks what OpenWork needs after the first roadmap's slices
(OWSAP, OWToO, signing, sandbox, GUI preview, local registry/sync,
policy, mobile) for people to trust it, build on it and stay. This
page tracks the long-horizon phases 7-12. It follows the same rule as
the [feature status matrix](status.md): a status claim here must point
at a test, a demo or a declared limit, and if release notes disagree
with this page, this page wins.

Status words: **Seed** = a first verifiable slice exists; **Partial** =
real pieces exist but the phase goal is not met; **Not started** = no
slice yet, only prerequisites. Nothing in phases 7-12 is done.

| Phase | Name | Status | Evidence today |
| --- | --- | --- | --- |
| 7 | Assurance | Partial | Checksums and optional signing scripts, in-file identity signing, fuzz-tested IPC parser, CI, `deny.toml`, `.gitleaks.toml` |
| 8 | OWToO Deep | Seed | 19 declared subsets at beta, seed corpus in `examples/owtoo-corpus/` with a differential check |
| 9 | Commons | Not started | Apache-2.0 license, `CONTRIBUTING.md`, local-only registry, payments inactive |
| 10 | Learning | Seed | Examples, browser playground, VS Code extension and LSP |
| 11 | Standard | Seed | Reference docs for language, OWToO, OWSAP and trust; sync export/import files |
| 12 | Forever | Partial | CI and packaging workflows, release-channel generator, security policy |

## Phase 7 — Assurance: proof, not promise

Goal: turn trust into verifiable evidence.

**Limits today**

- No reproducible builds and no build provenance: a user can check
  `SHA256SUMS` (`scripts/verify-release.sh`) but cannot rebuild the
  same binary from source and compare hashes.
- Release signing is optional and credential-dependent
  (`scripts/sign-release.sh` degrades to checksums only); unsigned
  Windows/macOS builds can still trigger SmartScreen/Gatekeeper, and
  in-file identity signing is not OS code signing.
- No SBOM is published with releases; dependency and secret scanning
  exist as configuration (`deny.toml`, `.gitleaks.toml`), not as a
  published audit trail.
- Fuzzing is narrow: the OWSAP IPC frame parser is fuzz-tested, the
  `.ow` parser, package format and OWToO frontends are not under
  continuous fuzzing.
- No formal specification or property tests for permissions, and no
  external audit or bug bounty. Strong sandbox enforcement is
  Linux-only (bubblewrap + seccomp); elsewhere the level is brokered
  and must stay labelled as such.

**Next verifiable steps**

- [ ] Property test for one critical permission claim (for example
      "no home-directory read without a declared `read` pattern"),
      run in CI; acceptance: the test fails when the check is removed.
- [ ] Time-boxed fuzz target for the `.ow` parser in CI with a
      checked-in seed corpus; acceptance: a crashing input becomes a
      regression test, not just a log line.
- [ ] Generate an SBOM in the release workflow and teach
      `scripts/verify-release.sh` to report its presence; acceptance:
      a release asset directory contains the SBOM and verification
      names it.
- [ ] Double-build check: build one platform binary twice from the
      same commit in clean environments and compare hashes;
      acceptance: a script prints both hashes and exits non-zero on
      mismatch, even if the first result is "not reproducible yet".
- [ ] Incident and revocation runbook exercised once on a simulated
      bad release; acceptance: the drill produces a dated note with
      patch, revocation and communication steps.

## Phase 8 — OWToO Deep Fidelity

Goal: OWToO holds up on real projects and common libraries without
losing semantic honesty.

**Limits today**

- Translation is a declared line-oriented subset per language
  ([owtoo.md](owtoo.md)): no objects, exceptions, async, closures or
  generics, and library coverage is not guided by real projects yet.
- The corpus is a seed: three programs in five languages
  (`examples/owtoo-corpus/`), not real-world projects, and not yet run
  in CI.
- Writing the seed corpus exposed gaps the corpus routes around,
  including three silent mistranslations that report 100% coverage:
  Python f-strings, Ruby `#{...}` interpolation and Python `//` are
  copied verbatim into invalid or wrong `.ow`. Go list literals,
  Go condition-only `for` and Go statement `i++` block instead.
  The full list with repro lines is in the corpus README.
- Numeric model differences (integer division, overflow, float
  formatting) are declared, not eliminated; equivalence is never
  claimed beyond the subset and its tests.

**Next verifiable steps**

- [ ] Block or correctly translate the three silent mistranslations;
      acceptance: each repro either exits 1 with the line named, or
      produces `.ow` whose output matches the original, with a
      regression test in `runner/src/owtoo.rs`.
- [ ] Support Go list literals (`xs := []int{10, 20, 30}`),
      condition-only `for` and statement `i++`; acceptance: a corpus
      program uses a list in all five languages.
- [ ] Run `examples/owtoo-corpus/check.sh` in CI; acceptance: a
      deliberate output change in one corpus file fails the build.
- [ ] Extend the same three programs to the remaining 14 languages;
      acceptance: 19/19 rows pass the differential check, or the
      blocking construct is recorded in the corpus README.
- [ ] Publish a per-release coverage report diff (constructs
      translated/blocked per language) so a fidelity regression is
      visible before release; acceptance: the report for two
      consecutive releases can be compared line by line.

## Phase 9 — Commons: governance and economy

Goal: a sustainable ecosystem that does not become an opaque gate.

**Limits today**

- There is no governance document, code of conduct, store moderation
  policy or appeals process; decisions rest with the maintainer.
- The registry is a local index only and payments are inactive, so
  creator economics (fees, donations, grants) do not exist yet and
  must not be promised.
- Bus factor is one: no maintainer map, succession plan or
  maintenance fund. Alternative registries are possible in principle
  (local index, signed files) but not demonstrated.

**Next verifiable steps**

- [ ] `GOVERNANCE.md` stating who decides what, how a decision can be
      appealed, and what happens if the maintainer is unavailable;
      acceptance: a reader can answer those three questions from the
      file alone.
- [ ] Store policy draft (moderation, malware, spam, appeals) written
      before any hosted store launches; acceptance: the draft is
      linked from the registry docs and marked draft.
- [ ] Maintainer map per area (runner, Launcher, OWToO frontends,
      packaging, docs) with a named backup or an explicit "none";
      acceptance: no area silently shows a single name.
- [ ] Demonstrate an alternative registry: export the local index,
      serve it from a different location, verify signatures and
      revocations there; acceptance: a scripted run imports it into a
      clean profile.
- [ ] Funding disclosure page (income, infrastructure costs, what
      money would fund first), even while amounts are zero;
      acceptance: the page exists and is dated.

## Phase 10 — Learning, accessibility and languages

Goal: OpenWork as an education and public tool, not only for
developers.

**Limits today**

- Documentation and UI are English-only; permission prompts are not
  localized, so the consent model is only as understandable as the
  user's English.
- GUI is a preview (HTML forms and Launcher forms), not native
  accessible widgets everywhere; keyboard, screen-reader and contrast
  behaviour are not covered by a published accessibility check.
- No curriculum, teacher material or exam mode exists. Exam mode in
  particular must not be built before its privacy limits are written
  down; surveillance-heavy proctoring is out of scope.
- Cheap devices and weak connections are a stated target, not a
  measured one.

**Next verifiable steps**

- [ ] One curriculum lesson built on the OWToO corpus (same program,
      five languages, one `.ow`); acceptance: a learner can finish it
      with only the playground or Launcher, no terminal.
- [ ] Accessibility checklist run on the Launcher (keyboard-only
      completion of open, inspect permissions, run in quarantine;
      screen-reader labels; contrast); acceptance: results and
      failures are recorded in the checklist, not just passes.
- [ ] Localize permission prompt strings into one additional language
      as a pilot; acceptance: the consent prompt renders fully in
      that language with no English fallback strings.
- [ ] Exam-mode specification before any code: what data is
      collected, what is never collected, retention, student notice;
      acceptance: the spec can be reviewed and rejected on privacy
      grounds alone.
- [ ] Offline classroom path: local registry mirror plus corpus on a
      USB stick, tested with networking disabled; acceptance: a
      clean machine installs and runs an exercise offline.

## Phase 11 — Open standard and interoperability

Goal: `.ow`, OWSAP and OWToO as specifications others can implement,
not only features of one product.

**Limits today**

- `docs/language.md`, `docs/owtoo.md`, `docs/owsap.md` and
  `docs/trust.md` are reference documentation for this implementation,
  not a versioned specification; pre-1.0 formats can still change.
- There is no conformance suite and no independent runtime, so
  "implementable by others" is unproven.
- Interoperability is file-based (sync export/import, portable
  manifests); there is no WASI/WASM, container, Flatpak or PWA bridge,
  and no documented exit path that migrates apps and data out.

**Next verifiable steps**

- [ ] Versioned specification of the package, manifest and permission
      model, separate from implementation notes; acceptance: a reader
      can implement package verification from the spec without reading
      the Rust source.
- [ ] Conformance fixtures: valid and invalid `.ow` files with expected
      verdicts, run against this runtime in CI; acceptance: flipping
      one expected verdict fails the build.
- [ ] Export/exit test: migrate an app plus its data out of OpenWork
      (source, data files, identity metadata) and document every loss;
      acceptance: the test script lists what survived and what did not.
- [ ] Interoperability decision note for WASI/WASM and PWA (adopt,
      bridge or reject, with reasons) before writing bridge code;
      acceptance: the note names the maintenance cost of each option.
- [ ] Trademark and certification note separating the free
      specification from the OpenWork name; acceptance: the note is
      linked from the specification.

## Phase 12 — Forever: sustainable maintenance

Goal: the project stays alive, secure and useful for years without
consuming its maintainers.

**Limits today**

- Only the latest release receives security fixes (`SECURITY.md`);
  there are no stable/beta/LTS channels with declared support windows.
- Automation covers builds and packaging channels
  (`scripts/release-channels.py` renders winget/Scoop/Homebrew/
  Flatpak manifests), but dependency, CVE, license and translation
  updates are not yet a single auditable routine.
- No continuity plan if the main registry, hosting or maintainer
  disappears; infrastructure costs and funding are not published
  (see phase 9).
- Surface area grows faster than deprecation: preview features
  (plugins listing, payments declared inactive) need explicit
  keep/finish/remove decisions.

**Next verifiable steps**

- [ ] Support-window policy: which channels exist, how long each is
      supported, how deprecations are announced; acceptance:
      `SECURITY.md` and the release docs state the same windows.
- [ ] Release runbook dry-run by a second person (or simulated
      absence): build, checksum, sign if credentials exist, publish,
      update channel manifests; acceptance: the dry-run log shows
      every step that still needs the maintainer.
- [ ] Scheduled dependency and license audit with a dated report;
      acceptance: the report lists outdated and vulnerable
      dependencies, or explicitly none.
- [ ] Keep/finish/remove decision recorded for each preview feature in
      the status matrix; acceptance: no preview row lacks a decision
      date.
- [ ] Annual roadmap review based on real users (installs, issues,
      corpus failures), scheduled in the repo; acceptance: the review
      note updates this page's statuses with evidence.

## How this page is maintained

A phase moves from Not started to Seed, or Seed to Partial, only with
a linked test, demo or document in the repository. A next step is
checked off only when its acceptance criterion can be re-run by
someone else. If a claim here stops being true, fixing this page is
part of fixing the claim.
