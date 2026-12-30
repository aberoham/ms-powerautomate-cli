# Releases

Pushing a tag `v<version>` that matches `Cargo.toml` starts `.github/workflows/release.yml`. It runs the
tests and the public-data lint, builds five archives, signs and notarizes the two for macOS, attests where
all of them came from, and publishes them. A version such as `0.2.0-rc.1`
becomes a pre-release.

**Versions** are plain semantic versions: a new feature raises the second number, a fix the third, and below 1.0.0 a new second number can also change
something that people rely on. There is no `-rc` in front of each. One is for a version that somebody should really try first.

## Check a download

```bash
gh attestation verify paflow-<tag>-<target>.tar.gz --repo aberoham/ms-powerautomate-cli
codesign --verify --strict --check-notarization paflow      # macOS
```

## Make a release

1. Set the version in `Cargo.toml`, build once so that `Cargo.lock` follows, and give it a heading in
   `CHANGELOG.md`. See that the note at the top of `README.md` is still true. Merge that to `main`.
2. Push the tag `v<version>` on that commit. Only an administrator of the repository can.
3. Approve the environment `release` when the workflow waits for it. The job that signs starts then.
4. Look at the run's summary. The release does not wait for **Verify signed macOS aarch64-apple-darwin**, so
   see that it passed before you tell anyone.
5. In [aberoham/homebrew-tap](https://github.com/aberoham/homebrew-tap), run the workflow **Update Paflow
   Formula**. It finds a stable release by itself on weekdays; a pre-release needs its tag.
6. Set the version on `main` to the next one with `-dev` behind it, such as `0.3.0-dev`, so that a build from
   `main` does not call itself the release.

**If a step fails,** read why, then run the failed jobs again; the unsigned archives are kept for that. If only the last step
failed, look at the release page first, and delete a release that is not whole. The tag stays.

## Signing on macOS

Programs for macOS carry the maintainer's Developer ID, the identifier `com.aberoham.paflow` and the hardened
runtime, and Apple has notarized them. **Keep the identifier.** With another one macOS takes the program for a
new one, and the keychain asks again. The signing job fails if a credential is missing, if the signature is not
the expected one, or if Apple does not accept the program.

A keychain item trusts the program that made it. An item made by a build of your own makes the keychain ask
about the released program. `paflow auth logout` with the old build, and a new sign-in with the released one,
make the item new.

**Who can sign.** The credentials are in the GitHub environment `release`, which accepts only `v*` tags and
waits for the maintainer's approval. The job that builds never sees them. The job that signs compiles nothing,
and starts the finished program only after the credentials are gone.

**Where it runs.** On GitHub's Intel image, or on the maintainer's own Apple silicon runner when the variable
`MAC_RUNNER` names it. The checks of a pull request run there too, except those of a fork or a bot, which always get the Intel image. Without the variable, the first run of the finished Apple
silicon program is the release's own check in step 4.

**`errSecInternalComponent`** with "unable to build chain" means that macOS did not find Apple's intermediate certificate
(Observed 2026-12-29). The job puts it into a keychain of its own, but `trustd` runs before that and may not look there.
Waiting does not help. Restarting `trustd` does, and the signing script does that once. The image of the maintainer's runners
also has the certificate in its System keychain, so there it should not come to that.

How the environment, the credentials and the tag rules are set up is in the tap's
[guide for a new project](https://github.com/aberoham/homebrew-tap/blob/main/docs/signing-a-new-project.md).
