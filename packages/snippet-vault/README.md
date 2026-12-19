# Snippet Vault

Keep reusable code snippets in `~/.snippet-vault.json` (override with the
`SNIPPET_VAULT_PATH` variable).

```sh
./run.sh seed
./run.sh list
./run.sh search json
./run.sh show 2
./run.sh add "Reverse a list" --language python --tags lists --code "print([1,2,3][::-1])"
./run.sh remove 1
```

License: Apache-2.0.
