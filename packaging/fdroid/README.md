# OpenWork Launcher F-Droid

This folder holds the files to submit OpenWork Launcher
(`dev.openwork.launcher`) to F-Droid.

Files:

- `metadata/dev.openwork.launcher.yml`: the fdroiddata metadata file. It
  pins the build to the commit that contains the F-Droid flavor, the
  prebuild script and the fastlane metadata.

The fastlane metadata (title, descriptions, changelog, icon and phone
screenshots for `en-US` and `it-IT`) lives in the repository root under
`fastlane/metadata/android/`, where F-Droid reads it.

See [`docs/fdroid.md`](../../docs/fdroid.md) for the build steps, the
behavior of the F-Droid flavor and the submission process.

## Submit to F-Droid

1. Fork `fdroid/fdroiddata` on GitLab.
2. Create a branch, for example `dev.openwork.launcher`.
3. Copy `metadata/dev.openwork.launcher.yml` to the `metadata/` folder of
   the fork.
4. Commit and push the branch, then open a merge request against `master`.
   Use the "New app" merge request template and read the
   [F-Droid inclusion policy](https://f-droid.org/docs/Inclusion_Policy/)
   and the [submission instructions](https://f-droid.org/docs/Submitting_to_F-Droid_Quick_Start_Guide/)
   first.
5. The reviewer runs `fdroid lint dev.openwork.launcher` and the build
   server builds the app from source. Check the build log and answer the
   reviewer's questions.

Before submitting, reread the English and Italian descriptions in
`fastlane/metadata/android/` and the metadata file. The F-Droid policy
allows AI-assisted work only with a human who reviews and approves the
submission.
