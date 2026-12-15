# Contributing a package

1. Create `packages/<name>/package.toml` with the required fields.
2. Add the package files next to it.
3. Validate locally: `ow install <name>` is not needed; check the manifest fields and that the entry file exists.
4. Open a pull request touching `packages/**`.
5. The `packages.yml` workflow validates every `package.toml` on the PR.
