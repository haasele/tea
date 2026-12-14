#!/bin/sh
# Install or upgrade the tea binary from the published GitHub releases.
#
#   curl -fsSL https://raw.githubusercontent.com/haasele/tea/main/install.sh | sh
#
# The script installs to ${TEA_INSTALL_DIR:-$HOME/.local/bin} without sudo,
# verifies the release checksum, and is safe to re-run (it upgrades in place).
# Only Linux x86_64 is supported.
set -eu

REPO=haasele/tea
PLATFORM=x86_64-unknown-linux-gnu
PLATFORM_V3=x86_64-v3-unknown-linux-gnu
DEFAULT_API="https://api.github.com/repos/$REPO/releases"
DEFAULT_DOWNLOAD="https://github.com/$REPO/releases/download"

usage() {
    cat <<'EOF'
Install or upgrade the tea binary.

Usage: install.sh [--beta] [--version TAG] [--uninstall] [--help]

  --beta           install the newest release, including prereleases
  --version TAG    install a specific release tag (for example v0.4.0)
  --uninstall      remove the installed tea binary
  --help           show this help

Environment:
  TEA_VARIANT            compat (glibc 2.28+, any x86-64 CPU) or modern (glibc
                         2.35+, x86-64-v3 CPU with AVX2); default: modern when
                         this machine qualifies, otherwise compat
  TEA_INSTALL_DIR        install directory (default: $HOME/.local/bin)
  TEA_UPDATE_API_URL     releases endpoint (default: the GitHub API)
  TEA_UPDATE_DOWNLOAD_URL  asset base URL (default: GitHub releases)
EOF
}

die() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

say() {
    printf '%s\n' "$*"
}

fetch() {
    url=$1
    destination=$2
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$url" -o "$destination" || die "download failed: $url"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$destination" "$url" || die "download failed: $url"
    else
        die "curl or wget is required"
    fi
}

beta=0
pinned=
uninstall=0
while [ "$#" -gt 0 ]; do
    case $1 in
        --beta)
            beta=1
            shift
            ;;
        --version)
            [ "$#" -ge 2 ] || die "--version requires a release tag"
            pinned=$2
            shift 2
            ;;
        --version=*)
            pinned=${1#--version=}
            [ -n "$pinned" ] || die "--version requires a release tag"
            shift
            ;;
        --uninstall)
            uninstall=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "unknown option: $1 (see --help)"
            ;;
    esac
done

if [ -n "${TEA_INSTALL_DIR:-}" ]; then
    install_dir=$TEA_INSTALL_DIR
elif [ -n "${HOME:-}" ]; then
    install_dir=$HOME/.local/bin
else
    die "HOME is unknown; set TEA_INSTALL_DIR to choose an install directory"
fi

if [ "$uninstall" -eq 1 ]; then
    if [ -f "$install_dir/tea" ]; then
        rm -f "$install_dir/tea" || die "cannot remove $install_dir/tea"
        say "Removed $install_dir/tea"
    else
        say "tea is not installed in $install_dir"
    fi
    exit 0
fi

os=$(uname -s 2>/dev/null || true)
arch=$(uname -m 2>/dev/null || true)
case "$os:$arch" in
    Linux:x86_64|Linux:amd64) ;;
    *)
        die "unsupported platform: ${os:-unknown} ${arch:-unknown} (only Linux x86_64 is supported)"
        ;;
esac

api_url=${TEA_UPDATE_API_URL:-$DEFAULT_API}
if [ -n "${TEA_UPDATE_DOWNLOAD_URL:-}" ]; then
    download_base=$TEA_UPDATE_DOWNLOAD_URL
elif [ -n "${TEA_UPDATE_API_URL:-}" ]; then
    root=${api_url%/}
    case $root in
        */releases) root=${root%/releases} ;;
    esac
    download_base=$root/download
else
    download_base=$DEFAULT_DOWNLOAD
fi

work=${TMPDIR:-/tmp}/tea-install.$$
umask 077
mkdir -p "$work" || die "cannot create $work"
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

if [ -n "$pinned" ]; then
    case $pinned in
        v*) tag=$pinned ;;
        *) tag=v$pinned ;;
    esac
elif [ "$beta" -eq 1 ]; then
    fetch "$api_url" "$work/releases.json"
    tag=$(
        awk '
        {
            line = $0
            while (match(line, /"tag_name"[ \t]*:[ \t]*"[^"]*"/)) {
                value = substr(line, RSTART, RLENGTH)
                sub(/.*"tag_name"[ \t]*:[ \t]*"/, "", value)
                sub(/"$/, "", value)
                if (value != "") {
                    v = value
                    sub(/^v/, "", v)
                    core = v
                    beta_num = -1
                    valid = 1
                    dash = index(v, "-")
                    if (dash > 0) {
                        core = substr(v, 1, dash - 1)
                        pre = substr(v, dash + 1)
                        if (pre !~ /^beta\.?[0-9]+$/) {
                            valid = 0
                        } else {
                            sub(/^beta\.?/, "", pre)
                            beta_num = pre + 0
                        }
                    }
                    count = split(core, parts, ".")
                    if (valid && count >= 3) {
                        major = parts[1] + 0
                        minor = parts[2] + 0
                        patch = parts[3] + 0
                        stable = (beta_num < 0) ? 1 : 0
                        if (beta_num < 0) {
                            beta_num = 0
                        }
                        if (best == "" ||
                            major > best_major ||
                            (major == best_major && minor > best_minor) ||
                            (major == best_major && minor == best_minor && patch > best_patch) ||
                            (major == best_major && minor == best_minor && patch == best_patch && stable > best_stable) ||
                            (major == best_major && minor == best_minor && patch == best_patch && stable == best_stable && beta_num > best_beta)) {
                            best = value
                            best_major = major
                            best_minor = minor
                            best_patch = patch
                            best_stable = stable
                            best_beta = beta_num
                        }
                    }
                }
                line = substr(line, RSTART + RLENGTH)
            }
        }
        END { if (best != "") print best }
        ' "$work/releases.json"
    )
    [ -n "$tag" ] || die "no releases found at $api_url"
else
    # The unauthenticated GitHub API is rate limited (HTTP 403 for many users
    # behind one address), so the stable path first asks the plain release page,
    # which redirects to `.../releases/tag/<tag>`, and only then the API.
    tag=
    if [ -z "${TEA_UPDATE_API_URL:-}" ]; then
        tag=$(
            curl -fsSI -o /dev/null -w '%{url_effective}' -L "https://github.com/$REPO/releases/latest" 2>/dev/null |
                sed -n 's#.*/releases/tag/\([^/?#]*\).*#\1#p' | head -n 1
        ) || tag=
    fi
    if [ -z "$tag" ]; then
        fetch "${api_url%/}/latest" "$work/latest.json"
        tag=$(sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$work/latest.json" | head -n 1)
    fi
    [ -n "$tag" ] || die "cannot determine the latest stable release"
fi

# Two builds are published: the default one runs on glibc 2.28+ (RHEL 8) with
# baseline x86-64 code; the `x86_64-v3` one needs glibc 2.35+ and a CPU with
# AVX2/BMI2/FMA/MOVBE and is faster. Pick the modern build when this machine
# can run it, and fall back to the default one when a release has no such asset.
machine_is_modern() {
    [ -r /proc/cpuinfo ] || return 1
    flags=$(sed -n 's/^flags[[:space:]]*:[[:space:]]*//p' /proc/cpuinfo | head -n 1)
    for flag in avx2 bmi2 fma movbe; do
        case " $flags " in
            *" $flag "*) ;;
            *) return 1 ;;
        esac
    done
    libc=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc //p')
    [ -n "$libc" ] || return 1
    major=${libc%%.*}
    minor=${libc#*.}
    minor=${minor%%.*}
    [ "$major" -gt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -ge 35 ]; }
}

want_modern=0
case ${TEA_VARIANT:-auto} in
    compat) ;;
    modern|v3) want_modern=1 ;;
    auto) if machine_is_modern; then want_modern=1; fi ;;
    *) die "unknown TEA_VARIANT: ${TEA_VARIANT} (use compat or modern)" ;;
esac

try_fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL "$1" -o "$2" 2>/dev/null
    else
        wget -qO "$2" "$1" 2>/dev/null
    fi
}

asset="tea-$tag-$PLATFORM.tar.gz"
archive=$work/$asset
if [ "$want_modern" -eq 1 ]; then
    modern_asset="tea-$tag-$PLATFORM_V3.tar.gz"
    if try_fetch "${download_base%/}/$tag/$modern_asset" "$work/$modern_asset"; then
        asset=$modern_asset
        archive=$work/$asset
        say "Installing the modern build (x86-64-v3, glibc 2.35+)"
    elif [ "${TEA_VARIANT:-auto}" != auto ]; then
        die "release $tag has no modern build ($modern_asset)"
    fi
fi
checksum_file=$archive.sha256
[ -f "$archive" ] || fetch "${download_base%/}/$tag/$asset" "$archive"
fetch "${download_base%/}/$tag/$asset.sha256" "$checksum_file"

expected=$(awk 'NR == 1 { print $1; exit }' "$checksum_file")
[ -n "$expected" ] || die "empty checksum file for $asset"
expected=$(printf '%s' "$expected" | tr 'ABCDEF' 'abcdef')

if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$archive" | awk 'NR == 1 { print $1; exit }')
elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$archive" | awk 'NR == 1 { print $1; exit }')
else
    die "sha256sum or shasum is required to verify the download"
fi
actual=$(printf '%s' "$actual" | tr 'ABCDEF' 'abcdef')
[ "$actual" = "$expected" ] || die "checksum mismatch for $asset (expected $expected, got $actual)"

mkdir "$work/extract" || die "cannot create $work/extract"
tar -xzf "$archive" -C "$work/extract" || die "cannot extract $asset"
inner=$work/extract/${asset%.tar.gz}
[ -f "$inner/tea" ] || die "$asset does not contain a tea binary"
chmod +x "$inner/tea" 2>/dev/null || true

release_version=${tag#v}
version_output=$("$inner/tea" --version 2>/dev/null || true)
case $version_output in
    *"$release_version"*) ;;
    *) die "the downloaded binary failed its smoke test (got: ${version_output:-nothing})" ;;
esac

hydro_commit=
if [ -f "$inner/HYDRO_COMMIT" ]; then
    hydro_commit=$(sed -n '1p' "$inner/HYDRO_COMMIT")
fi

mkdir -p "$install_dir" || die "cannot create $install_dir"
target=$install_dir/tea
temporary=$install_dir/.tea.tmp.$$
cp "$inner/tea" "$temporary" || die "cannot write to $install_dir (try TEA_INSTALL_DIR)"
chmod 755 "$temporary"
if ! mv -f "$temporary" "$target"; then
    rm -f "$temporary"
    die "cannot install to $target (permission denied? try sudo or set TEA_INSTALL_DIR)"
fi

say "Installed tea $release_version to $target"
if [ -n "$hydro_commit" ]; then
    say "Hydro commit: $hydro_commit"
fi
case ":${PATH:-}:" in
    *":$install_dir:"*) ;;
    *)
        say "Add $install_dir to your PATH, for example:"
        say "  export PATH=\"$install_dir:\$PATH\""
        ;;
esac
