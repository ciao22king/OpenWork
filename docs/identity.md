# Publisher identity and signing

A signed `.ow` file carries its publisher identity inside the file:
renaming or moving it changes nothing, changing one byte breaks the
signature.

```sh
ow keygen                 # create ~/.openwork/keys/publisher (Ed25519)
ow sign app.ow            # embed the signature block in the file
ow verify app.ow          # intact (trusted/untrusted) / modified / unsigned / revoked
```

Signing uses the system `ssh-keygen -Y` (OpenSSH signatures) — real
Ed25519 cryptography with no new dependency, the same pattern as
`sqlite3` and `curl`. Without OpenSSH installed, `ow` says so and
refuses to pretend. `OW_SSH_KEYGEN` overrides the binary. Keys live
under `~/.openwork/keys/` (`OW_HOME` is respected), private keys with
mode 0600 on Unix.

The signature block is comment lines at the end of the file
(`# ow-signature v1`, publisher public key, hex signature), so a signed
app still runs everywhere a plain `.ow` runs. The block must be the
last thing in the file: anything appended after it counts as
modification, never as unsigned. Verification strips the block,
checks the canonical content, and reports:

- **signed and intact, publisher `SHA256:...` (trusted publisher)** —
  the signature verifies and you recorded consent for this key (see
  below);
- **signed and intact, publisher `SHA256:...` (untrusted publisher)**
  — the signature is real, but the key is a stranger to you. This
  still exits 0: intact-but-unknown is information, not corruption;
- **MODIFIED after signing** — the signature does not match;
- **unsigned** — no embedded signature (certificate checks still run);
- **publisher key REVOKED** — the key is listed in
  `~/.openwork/revoked.tsv` (one public key or `SHA256:` fingerprint
  per line). Revocation wins over trust.

The fingerprint is the standard OpenSSH one (`ssh-keygen -lf` prints
the same value): SHA-256 of the public key blob, base64. The public
key comment never affects identity, trust or revocation.

## Trusting a publisher

Trust is explicit consent, recorded by fingerprint — never inferred
from a valid signature:

```sh
ow verify app.ow                                  # note the SHA256: fingerprint
ow trust publisher SHA256:... --label Alice       # record consent
ow trust publisher list                           # who is trusted
ow trust publisher forget SHA256:...              # withdraw consent
```

`ow trust key ...` is an alias, and a full public key line is also
accepted and reduced to its fingerprint. Consent is persisted in
`~/.openwork/trusted-publishers.tsv` (fingerprint, label, public key
when known), written atomically with mode 0600. A corrupt trust list
fails closed: `ow verify` reports the bad line instead of guessing.
Trusting a fingerprint you copied from a channel you do not control
proves nothing — compare it through a second channel, like SSH host
keys. There is no central registry of verified publishers and no
claim that a trusted key belongs to a particular person; the label is
yours.

## Rotating a key

```sh
ow keygen --rotate        # archive the old key, create a fresh one
ow keygen work --rotate   # named keys rotate the same way
```

Rotation generates the replacement first (so a failure leaves the
current key untouched), archives the old pair under
`~/.openwork/keys/archive/publisher-1`, `publisher-2`, ... (never
overwriting an earlier archive), installs the new key, and appends
the old/new fingerprints to `publisher.rotations.tsv`. Apps signed
with the old key keep verifying — the publisher public key travels
inside each signed file — and stay trusted if the old fingerprint was
trusted. The new key is **not** trusted automatically: record consent
for its fingerprint explicitly, and tell your users the new
fingerprint through a channel they already trust. Keep the archived
private key only as long as you might need to re-sign old releases;
anyone holding it can sign as the old publisher.

Back up the private key file: losing it means a new publisher
identity. Verified publisher identities (a central directory) and
runtime notarization for Windows/macOS are later roadmap steps;
platform warnings (SmartScreen, Gatekeeper) are never bypassed.
