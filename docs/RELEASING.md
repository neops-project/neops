# Making a release

Releases are built by GitHub Actions from a tag. The files are built on AlmaLinux 8
(glibc 2.28), because a program built against an old glibc runs on newer ones
and not the other way round. That one build serves Debian 11+, Ubuntu 20.04+,
RHEL 8+, Fedora, openSUSE and Arch. A static musl build is deliberately not
used: neops asks the C library for translated dates and the decimal mark, and
musl has no translations to give.

## What comes out

| File | For |
|---|---|
| `neops-<version>-x86_64-linux.tar.gz` | any distribution: program, man page, license |
| `neops_<version>-1_amd64.deb` | Debian, Ubuntu, Mint |
| `neops-<version>-1.x86_64.rpm` | Fedora, RHEL, Alma, openSUSE |
| `SHA256SUMS` | checksums of the above |

On the release page the files carry the same names every time
(`neops_amd64.deb`, `neops_x86_64.rpm`, `neops_x86_64-linux.tar.gz`,
`SHA256SUMS`), so that
`https://github.com/neops-project/neops/releases/latest/download/<name>`
always gives the newest one. The one-line install commands at the top of the
README rely on that. (`packaging/release.sh` itself writes the versioned names
shown above; the workflow renames copies of them.)

## Steps

1. Raise `version` in `Cargo.toml` (and `pkgver` in `packaging/arch/PKGBUILD`),
   and commit.
2. Tag and push:
   ```bash
   git tag v0.2.0
   git push origin main v0.2.0
   ```
   The tag must read `v` plus the version in `Cargo.toml`; the build stops if
   they differ.
3. Watch the run under the **Actions** tab: `build` makes the files and
   `publish` creates the release.

Every push to `main` and every pull request also runs `ci` (format, lints, unit
tests). If a release run fails, fix the cause, delete the tag
(`git push --delete origin v0.2.0`, `git tag -d v0.2.0`) and tag again.

## Building by hand

On any machine with Docker:

```bash
docker run --rm -v "$PWD":/src -w /src almalinux:8 \
  sh -c 'sh packaging/setup-builder.sh && sh packaging/release.sh'
ls dist/
```

(The files in `dist/` then belong to root; `sudo chown -R "$USER" dist`.)

## Arch Linux

`packaging/arch/PKGBUILD` builds from the source archive of a tag. After tagging, run
`updpkgsums` in that folder to fill in the checksum and `makepkg -si` to try it.
To publish it for everyone, upload it to the
[AUR](https://wiki.archlinux.org/title/AUR_submission_guidelines).

## Requirements

- GitHub's hosted runners are free for public repositories. The `build` job
  runs in an `almalinux:8` container on one of them.
- If the workflow cannot create the release, build by hand (above) and attach
  the files under **Releases → Draft a new release**, with the names from the
  table above.
- Other CPU types, such as `aarch64`, need a runner of that type: copy the
  `build` job, run it on an ARM runner (GitHub offers `ubuntu-24.04-arm`), and
  add the files to `publish`.
