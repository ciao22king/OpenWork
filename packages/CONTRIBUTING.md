# Contributing a package

1. Create `packages/<name>/package.toml` with the required fields.
2. Add the package files next to it. If the package uses more than the entry
   file, list every file in the optional `files` field (comma-separated
   relative paths).
3. Validate locally: check the manifest fields and that the entry file and
   every file in `files` exist. Run the package tests (`cargo test` for a Rust
   package).
4. Open a pull request touching `packages/**`.
5. The `packages.yml` workflow validates every `package.toml` on the PR,
   including the `files` list.
