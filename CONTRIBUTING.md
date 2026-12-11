# Contributing to Tea

Tea is the toolchain repository for the sibling Hydro runtime monorepo.

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
./scripts/verify.sh
```

The build script embeds a compressed `libhydro_runtime.a` in `tea`; set
`TEA_SKIP_EMBED=1` or `TEA_RUNTIME_LIB_PREBUILT=<path>` to speed up local
builds. `scripts/verify.sh` builds `../hydro` and copies
`libhydro_runtime.a` next to the test binaries for the AOT tests that still
gate on a disk archive. Agents edit disjoint files and do not run
builds/tests/formatters themselves.
