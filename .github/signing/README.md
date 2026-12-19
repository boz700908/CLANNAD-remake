# Fork release identity

Publisher: `CLANNAD-remake boz700908`.

The public certificate is [publisher-certificate.pem](publisher-certificate.pem).
Its SHA-256 fingerprint is pinned in [publisher.json](publisher.json). Original
source authorship remains unchanged in `Cargo.toml`.

The encrypted PKCS#12 key and password live in repository Actions Secrets:

- `CLANNAD_RELEASE_P12_BASE64`
- `CLANNAD_RELEASE_PASSWORD`

Private credentials must never be committed or uploaded as build artifacts.
Local credentials are kept outside the checkout in
`~/.android/clannad-remake-boz700908-signing/`. Retain this identity for updates;
do not generate a new key during a build.

Windows release builds sign the executable and attach a detached signature to
the ordinary portable ZIP. Android uses the same key for APK signing. Linux
archives receive detached publisher signatures. macOS apps use a temporary
keychain for self-signing and also receive archive signatures. iOS remains a
sideloadable IPA, with publisher integrity signatures for the IPA and matching
resources; a sideloading tool supplies its Apple installation signature.
Switch NRO and the homebrew kit archive receive integrity signatures. These are
publisher signatures, not Apple notarization, public Windows CA trust, or
Nintendo authorization.

Changing the Android signer prevents an in-place update of an installation
signed by the old key. Keep existing player data until a verified migration or
separate installation is available; never silently uninstall an existing game.

`android-local-debug.lineage` is a public Android proof of rotation from this
workspace's earlier local test certificate to the pinned fork publisher. It
contains no private keys. It applies only to installations signed with that
particular local key, not arbitrary debug keys or upstream releases. The local
transition APK uses both signers and rotation from API 28, retaining API 24
compatibility; later publisher updates retain the new identity.

To verify an artifact using the public certificate:

```sh
openssl cms -verify -binary -inform DER \
  -in package.zip.sig -content package.zip \
  -CAfile publisher-certificate.pem -purpose any -out /dev/null
```

The `Fork signing identity` workflow verifies the pinned PKCS#12 identity and a
complete detached-signature round trip on every platform branch. No release is
published merely by configuring or testing the key.
