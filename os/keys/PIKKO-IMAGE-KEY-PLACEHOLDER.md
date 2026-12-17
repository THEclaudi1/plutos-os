# Plutos OS image signing key: founder's chore

No key exists yet, and no tool or CI job creates one.

1. Create a minisign key pair on your own machine: `minisign -G -W -p pikko-image.pub -s pikko-image.key`
   (`-W` makes an unencrypted secret key, which the release job needs because nobody can type a
   password in CI).
2. Store the contents of `pikko-image.key` as the repository secret `PIKKO_IMAGE_SIGNING_KEY`
   (GitHub: Settings > Secrets and variables > Actions). Keep an offline copy. Never commit it.
3. Commit only the public half as `os/keys/pikko-image.pub` (replacing nothing here: this
   file stays as the note).
4. After the name and logo identity check, set the repository variable `PIKKO_IMAGE_PUBLISH`
   to `true`. Until then `release.yml`'s `publish-image` job does not run.

`os/image/sign.sh` signs `SHA256SUMS`; `sign.sh --verify os/keys/pikko-image.pub DIR` checks a
download. The release job fails (it does not skip) if the secret or `pikko-image.pub` is missing
while `PIKKO_IMAGE_PUBLISH` is `true`.
