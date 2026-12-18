# Making a release

Releases are built by GitLab CI from a tag. The files are built on AlmaLinux 8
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

The release gives each file a fixed alias (`neops_amd64.deb`,
`neops_x86_64.rpm`, `neops_x86_64-linux.tar.gz`, `SHA256SUMS`), so that
`https://gitlab.hof-university.de/SvenPetersen/neops/-/releases/permalink/latest/downloads/<alias>`
always gives the newest one. The one-line install commands at the top of the
README rely on that, and on GitLab 15.9 or newer. The project must be visible
to the people who download.

They are attached to the release under **Deploy → Releases**, and stored in the
package registry under **Deploy → Package registry**.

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
3. Watch the pipeline under **Build → Pipelines**: `build:x86_64` makes the
   files and `release` publishes them.

Every push also runs `check` (format, lints, unit tests). To build the files
without a tag, run the pipeline by hand: **Build → Pipelines → Run pipeline**.

## Building by hand

On any machine with Docker:

```bash
docker run --rm -v "$PWD":/src -w /src almalinux:8 \
  sh -c 'sh packaging/setup-builder.sh && sh packaging/release.sh'
ls dist/
```

(The files in `dist/` then belong to root; `sudo chown -R "$USER" dist`.)

## Arch Linux

`packaging/arch/PKGBUILD` builds from the source of a tag. After tagging, run
`updpkgsums` in that folder to fill in the checksum and `makepkg -si` to try it.
To publish it for everyone, upload it to the
[AUR](https://wiki.archlinux.org/title/AUR_submission_guidelines).

## Requirements

- A runner that can run Docker images (**Settings → CI/CD → Runners**). The
  `release` job uses the `release-cli` image from `registry.gitlab.com`; if the
  runner cannot pull it, create the release by hand in the web interface and
  upload the files from the `build:x86_64` job's artifacts.
- Other CPU types, such as `aarch64`, need a runner of that type: copy the
  `build:x86_64` job, add the runner's tag, and add the files to `release`.
