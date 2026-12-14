#!/bin/bash
# Builds and smoke-tests the release binary inside an AlmaLinux 8 container.
# Called by .github/workflows/release.yml with the checkout mounted at /w.
set -euo pipefail

dnf -y install gcc gcc-c++ make git curl tar which binutils pkgconf-pkg-config \
    bzip2-devel xz-devel zlib-devel libzstd-devel expat-devel sqlite-devel \
    gdbm-devel openssl-devel python3

curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
# shellcheck disable=SC1091
. "$HOME/.cargo/env"

# Tea path-depends on the sibling checkout `../hydro`.
ln -sfn "/w/${WORKSPACE_NAME}/hydro-src" /w/hydro

TEA_RELEASE_VERSION="${TAG#v}" cargo build --release --locked

newest="$(objdump -T target/release/tea | grep -o 'GLIBC_2\.[0-9]*' | sort -uV | tail -n 1)"
echo "newest glibc symbol required: ${newest}"
if [ "$(printf '%s\nGLIBC_2.28\n' "$newest" | sort -V | tail -n 1)" != "GLIBC_2.28" ]; then
    echo "tea needs ${newest}, newer than the glibc 2.28 baseline (RHEL 8)"
    exit 1
fi

./target/release/tea --version
./target/release/tea doctor
printf 'print("hello from tea release")\n' > /tmp/hello.py
./target/release/tea infuse /tmp/hello.py

# Hand the build products back to the runner user.
chown -R "${HOST_UID}:${HOST_GID}" target
