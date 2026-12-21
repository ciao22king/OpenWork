# F-Droid

OpenWork Launcher (`dev.openwork.launcher`) is prepared for F-Droid. F-Droid
builds the app from source with its own key and publishes it in the main
repository.

## License and F-Droid requirements

- **License**: OpenWork is Apache-2.0 (`LICENSE`, `NOTICE`). F-Droid
  accepts it.
- **No proprietary dependencies**: the Android build uses the Android SDK,
  AndroidX (`webkit`, `appcompat`, `activity-ktx`), Material Components and
  Kotlin, all Apache-2.0. There are no Google Play services, no ads SDK, no
  analytics and no closed-source libraries. The Rust crates, the Go
  translator and the frontend packages are free software; see
  `THIRD_PARTY_NOTICES.md`.
- **Built from source**: F-Droid compiles the frontend, the `ow` CLI
  (`libow.so`), the translator (`libow_translate.so`) and the Tauri library
  (`libopenwork_launcher_lib.so`) in its build server. No prebuilt OpenWork
  binary is downloaded.
- **Signing**: the release keystore in
  `launcher/src-tauri/gen/android/signing/` is for the GitHub releases only.
  The `fdroid` flavor release build has no `signingConfig`; F-Droid removes
  the signing block from the Gradle files and signs the APK with its key.
  The CI workflow checks that the APK is unsigned.
- **No self-update**: the F-Droid APK does not download or install APKs. It
  does not request `android.permission.REQUEST_INSTALL_PACKAGES` and does
  not declare the update `FileProvider`.
- **Runtime downloads**: the app downloads OpenWork packages and `ow`/release
  information from GitHub when the user asks. No executable code or app
  update is downloaded and run by the F-Droid build. The `ow` CLI and the
  framework are bundled in the APK and update together with the app from
  F-Droid.

## The `fdroid` product flavor

`launcher/src-tauri/gen/android/app/build.gradle.kts` adds a `fdroid` flavor
to the existing `abi` flavor dimension (next to `universal`, `arm64`, `arm`,
`x86` and `x86_64`). It has no ABI filters of its own, so the APK includes
`arm64-v8a`, `armeabi-v7a`, `x86_64` and `x86`.

The task is `assembleFdroidRelease` in `launcher/src-tauri/gen/android`;
fdroiddata uses `gradle: [fdroid]`.

What changes in the F-Droid build:

- **Build-time flag**: for `fdroid` tasks `BuildTask.kt` sets `OW_FDROID=1`.
  `launcher/src-tauri/build.rs` turns it into the compile-time cfg
  `openwork_fdroid`. The GitHub tasks never set it.
- **Update logic** (`launcher/src-tauri/src/lib.rs`): when
  `openwork_fdroid` is set, `install_kind_for` returns `fdroid`. The
  Settings Updates card still checks the latest GitHub release and shows
  the installed Launcher, `ow` CLI and framework versions, but it never
  downloads or installs an APK. The text says that OpenWork Launcher, the
  `ow` CLI and the framework are updated by F-Droid and update together.
  The automatic update switch is hidden and automatic checks never install
  anything.
- **Manifest**: `app/src/fdroid/AndroidManifest.xml` removes
  `android.permission.REQUEST_INSTALL_PACKAGES` and the
  `dev.openwork.launcher.fileprovider` provider with `tools:node="remove"`.
  The `INTERNET` permission stays (packages, version check, Terminal).
- **Frontend**: `launcher/src/main.ts` and `launcher/src/types.ts` read the
  new `fdroid` field of `SystemStatus` and show the F-Droid update note in
  English and Italian.

The GitHub release APKs (`assembleUniversalRelease`, `assembleArm64Release`
and the other ABI tasks, built by `npx tauri android build`) keep the
signed release flavor and the normal in-app updater.

## Production mode (`custom-protocol`)

Tauri decides between development and production mode with the
`custom-protocol` Cargo feature, not with the Gradle build type. With the
feature on, the frontend built into `launcher/dist` (`frontendDist`) is
embedded in the library and served over the custom protocol. With it off,
the app loads the `devUrl` development server
(`http://127.0.0.1:1420`) instead, which does not exist on a phone: the
installed APK opens on a black screen with a "Failed to request
http://127.0.0.1:1420/" error.

The Tauri CLI manages the feature for its own builds, but the F-Droid
build runs Gradle and cargo directly, so the feature is pinned in three
places:

- `launcher/src-tauri/Cargo.toml` declares
  `default = ["custom-protocol"]`, so every plain cargo build is a
  production build. `tauri dev` and `tauri android dev` pass
  `--no-default-features` and keep using the dev server.
- `BuildTask.kt` passes `--features custom-protocol` explicitly for
  release tasks and `--no-default-features` for debug tasks, and
  `scripts/fdroid-prebuild.sh` does the same for its release library
  build. The Flatpak manifest passes it too.
- `launcher/src-tauri/src/lib.rs` refuses to compile a release build
  without the feature, so this cannot regress into a black-screen APK.

Because production builds embed `launcher/dist`, build the frontend
(`npm run build` in `launcher/`, done by the prebuild script) before
compiling the library in release mode, or use `--no-default-features`
for a development-mode check without it.

## Build locally

Requirements: Android SDK with `platforms;android-37.0`,
`build-tools;37.0.0` and `ndk;29.0.14206865`, JDK 21, Node.js 22, Go,
Rust with rustup. `ANDROID_HOME` must point to the SDK (the NDK is found
under `$ANDROID_HOME/ndk`, or set `ANDROID_NDK_HOME`).

```sh
bash scripts/fdroid-prebuild.sh
cd launcher/src-tauri/gen/android
./gradlew --no-daemon assembleFdroidRelease
```

The APK is in
`launcher/src-tauri/gen/android/app/build/outputs/apk/fdroid/release/`.
It is unsigned; sign it with your own key to install it on a phone.

The script builds the frontend (`npm ci`, `npm run build`), the four ABIs
of `libow.so` and `libow_translate.so`, writes the Tauri Gradle files and
the plugin config, and is the same script that `.github/workflows/fdroid.yml`
and fdroiddata run in `prebuild`.

## F-Droid metadata

- `fastlane/metadata/android/en-US/` and `it-IT/`: `title.txt`,
  `short_description.txt`, `full_description.txt`,
  `changelogs/4.txt` (versionCode 4 for 0.0.4), `images/icon.png` and
  `images/phoneScreenshots/*.png` (1080x1920 screenshots of the Launcher
  UI).
- `packaging/fdroid/metadata/dev.openwork.launcher.yml`: the file to copy
  into `fdroid/fdroiddata`. It sets `Categories`, `License: Apache-2.0`,
  `SourceCode`, `IssueTracker`, `Repo`, `Builds` (versionName 0.0.4,
  versionCode 4, pinned commit, `subdir: launcher/src-tauri/gen/android`,
  `ndk: 29.0.14206865`, `gradle: [fdroid]`, `prebuild`, `sudo`),
  `AutoUpdateMode: Version`, `UpdateCheckMode: Tags`, `UpdateCheckData`
  (reads `versionCode` and `versionName` from `app/build.gradle.kts` at each
  tag) and `MaintainerNotes`.
- `packaging/fdroid/README.md`: the submission steps.

### Anti-features

No `AntiFeatures` entry is declared. The official F-Droid antifeature IDs
(Ads, DisabledAlgorithm, KnownVuln, NonFreeAdd, NonFreeAssets, NonFreeDep,
NonFreeNet, NoSourceSince, TetheredNet, Tracking) have no match for these
features:

- the Terminal page runs shell commands on the device, and the user can
  optionally use root through Magisk;
- language tools are installed by the user in Termux;
- packages and CLI release files are downloaded from GitHub when the user
  asks.

The app has no ads and no tracking. It works offline for local projects.
The full description and the changelog state the Terminal, the optional
root, the GitHub downloads and the F-Droid update rule, and
`MaintainerNotes` repeats them for reviewers.

## CI

`.github/workflows/fdroid.yml` runs on pushes and pull requests that touch
the Launcher, the prebuild script, fastlane, the F-Droid metadata or the
workflow. It installs the same SDK, NDK, JDK, Node.js, Go and Rust targets
as the Android release job, runs `scripts/fdroid-prebuild.sh`, builds
`assembleFdroidRelease`, and checks the APK with `aapt2`, `unzip` and
`apksigner`:

- package `dev.openwork.launcher`, versionCode 4, versionName 0.0.4,
  minSdk 24, targetSdk 37;
- no `REQUEST_INSTALL_PACKAGES` permission, no update `FileProvider`, the
  `INTERNET` permission is present;
- all four ABIs contain `libopenwork_launcher_lib.so`, `libow.so` and
  `libow_translate.so`;
- the library contains the F-Droid update message;
- the APK is unsigned.

## Submit to F-Droid

The official submission is a merge request against `fdroid/fdroiddata` on
GitLab:

1. Read the F-Droid [inclusion policy](https://f-droid.org/docs/Inclusion_Policy/)
   and the [quick start guide](https://f-droid.org/docs/Submitting_to_F-Droid_Quick_Start_Guide/).
2. Reread and approve the metadata in `packaging/fdroid/metadata/` and the
   fastlane texts. F-Droid accepts AI-assisted work only when a human
   reviews and takes responsibility for the submission.
3. Fork `fdroid/fdroiddata` and create a branch.
4. Copy `packaging/fdroid/metadata/dev.openwork.launcher.yml` to
   `metadata/dev.openwork.launcher.yml` in the fork.
5. Commit, push, and open a merge request against `master` with the
   "New app" template. Describe the app, the Apache-2.0 license, the
   F-Droid flavor and the fact that the update check is disabled.
6. Watch the pipeline: `fdroid lint` checks the metadata, then the build
   server builds the app. If the reviewer asks for changes, update the
   metadata or the upstream commit, then push to the same branch.

When a new OpenWork release is tagged, the `Version` auto-update mode
proposes a merge request with the new `versionName`, `versionCode` and
commit.
