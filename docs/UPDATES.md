# Updating Tea

Tea has two independent update paths:

- **`tea update`** updates a project's Python dependencies (`uv.lock`).
- **`tea upgrade`** updates the `tea` binary itself.

The first is the `cargo update`/`uv lock --upgrade` analogue; the second is the
`rustup self update` analogue. Neither command changes a project's source.

## Project dependencies: `tea update`

```bash
tea update                  # upgrade every dependency, then sync
tea update numpy pandas     # upgrade only the named packages
tea update --no-sync        # rewrite uv.lock, leave the environment alone
tea update --dry-run        # print the diff, restore uv.lock
```

`tea update` locates the nearest `pyproject.toml` (like uv), runs
`uv lock --upgrade` for a full upgrade or one `--upgrade-package <name>` per
named package, and then runs `uv sync` unless `--no-sync` is given. It prints
the lockfile changes it parsed:

```
Updated numpy 1.26.0 -> 2.0.1
Added polars 1.2.0
Removed old-package 0.3.0
```

`--dry-run` runs the resolver, reports the same diff and restores the previous
`uv.lock` before exiting. A directory without a `pyproject.toml` is a setup
error (exit status 2). `TEA_UV` selects a different uv executable.

## The binary: `tea upgrade`

```bash
tea upgrade                    # newest stable release
tea upgrade --beta             # newest release, including v0.N.0-beta.K
tea upgrade --check            # report only; exit 10 means an update exists
tea upgrade --version v0.4.0   # pin a release (downgrade needs --force)
tea upgrade --force            # reinstall the same version
tea upgrade --dry-run          # report the plan without downloading
```

On Linux x86_64 the command fetches
`https://api.github.com/repos/haasele/tea/releases`, ignores drafts and (unless
`--beta` is given) prereleases, and compares the selected release with the
running version. When an update is needed it downloads
`tea-<tag>-x86_64-unknown-linux-gnu.tar.gz` and its `.sha256`, verifies the
checksum, extracts the archive, smoke-tests the new binary (`<new> --version`)
and atomically replaces the running executable: the new bytes are written to a
temporary file in the install directory, synced, and renamed over the target.
The previous binary is kept as `<name>.old` until the replacement succeeds.

The embedded Hydro commit from the tarball's `HYDRO_COMMIT` file is printed
after a successful upgrade.

### Release channels

| Channel | Selected by | Example |
|---|---|---|
| stable | default | `v0.4.0` |
| beta | `--beta` | `v0.5.0-beta.2` |

Prereleases sort below their final release (`0.4.0-beta.2 < 0.4.0`) and by
beta number (`0.4.0-beta.1 < 0.4.0-beta.2`). With `--beta`, a stable release of
the same or a higher version wins over its betas. Without `--beta`, an
installed beta is updated to the newest stable that is at least as new.

### Exit codes

| Code | Meaning |
|---|---|
| 0 | success, or already up to date |
| 1 | user/network error (offline, rate limit, checksum mismatch, missing asset) |
| 2 | setup error (unwritable install directory, no running executable) |
| 10 | `--check` only: an update is available; nothing was modified |

### Errors

| Situation | Message / action |
|---|---|
| offline | `network unavailable (offline?)`; check the connection or `HTTPS_PROXY` |
| GitHub rate limit | suggests `GITHUB_TOKEN` or `GH_TOKEN` |
| no asset for the platform | names `x86_64-unknown-linux-gnu`; other platforms are not published |
| checksum mismatch | prints expected/actual and leaves the installed binary untouched |
| unwritable install directory | prints the path and suggests `sudo tea upgrade` or `TEA_UPDATE_TARGET` |
| pinned release missing | suggests `--beta` for prereleases |
| downgrade without `--force` | refuses and asks for `--force` |

### Environment

| Variable | Meaning |
|---|---|
| `GITHUB_TOKEN`, `GH_TOKEN` | authenticate the GitHub API request |
| `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY` | HTTP proxy (also `NO_PROXY`) |
| `TEA_RELEASE_VERSION` | compile-time release version used by CI; `tea --version` falls back to `Cargo.toml` |
| `TEA_UPDATE_API_URL` | releases endpoint override (tests and mirrors) |
| `TEA_UPDATE_DOWNLOAD_URL` | `install.sh` asset base URL override |
| `TEA_UPDATE_TARGET` | executable to replace instead of the running one (tests) |

## First install: `install.sh`

```bash
curl -fsSL https://raw.githubusercontent.com/haasele/tea/main/install.sh | sh
```

The POSIX `sh` installer detects Linux x86_64, fetches the newest stable
release (or the newest prerelease with `--beta`, or `--version TAG`), verifies
the SHA-256 checksum with `sha256sum` or `shasum -a 256`, and installs `tea` to
`${TEA_INSTALL_DIR:-$HOME/.local/bin}` without `sudo`. It creates the directory,
moves the binary into place atomically, prints the version and the embedded
Hydro commit, and suggests a `PATH` entry when the directory is not on `PATH`.
Re-running it upgrades the binary; `--uninstall` removes it. `curl` and `wget`
are both supported.

The release workflow exports `TEA_RELEASE_VERSION` from the release tag before
`cargo build`, so a published binary reports its release version rather than the
workspace manifest version.

## Two builds per release

Every release publishes two Linux x86_64 builds of the same source:

| Asset | Runs on | Notes |
|---|---|---|
| `tea-<tag>-x86_64-unknown-linux-gnu.tar.gz` | glibc 2.28 and newer (RHEL 8 and later), any x86-64 CPU | built in an AlmaLinux 8 container; the default |
| `tea-<tag>-x86_64-v3-unknown-linux-gnu.tar.gz` | glibc 2.35 and newer, CPUs with AVX2/BMI2/FMA/MOVBE | compiled for x86-64-v3, C libraries linked statically |

`install.sh` picks the modern build when the machine qualifies and falls back
to the default one when a release has no such asset; `TEA_VARIANT=compat` or
`TEA_VARIANT=modern` forces a choice. `tea upgrade` stays on the build flavor
of the running binary.
