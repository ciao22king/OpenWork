# OpenWork packages

A package is a small, self-contained project that can be installed with
`ow install <name>`.

## Layout

```
packages/<name>/
  package.toml
  <entry file and other files>
```

## package.toml fields

- `name` (required): package name, must match the folder name.
- `version` (required): version string.
- `description` (required): one-line description.
- `author` (required): author name.
- `entry` (required): the `.ow` file or script to run.
- `homepage` (optional): project home page URL.

Only letters, digits, `-` and `_` are allowed in package names.

## Adding a package

See `CONTRIBUTING.md`.
