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

## License and contributor terms

Tea is licensed under the **Functional Source License 1.1 (ALv2 future license)**,
see [`LICENSE`](LICENSE), [`LICENSE-EXCEPTIONS.md`](LICENSE-EXCEPTIONS.md) and
[`TRADEMARKS.md`](TRADEMARKS.md). By submitting a contribution you confirm that:

1. you wrote it or have the right to submit it, and you certify the
   [Developer Certificate of Origin 1.1](https://developercertificate.org/): every
   commit must carry a `Signed-off-by: Your Name <you@example.com>` line
   (`git commit -s`);
2. you license your contribution to the project under the same license
   (FSL-1.1-ALv2 with the additional permissions);
3. you additionally grant The Hydro Authors a perpetual, worldwide, non-exclusive,
   irrevocable, royalty-free, sublicensable license to use, modify, distribute and
   **relicense** your contribution under other terms, including commercial and
   proprietary terms, so that the project can offer commercial licenses and support.

If you cannot agree to point 3, please open an issue before sending a patch. Files
that carry their own license (vendored CPython stdlib, the vendored parser) keep it.

