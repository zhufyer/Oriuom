# Contributing to Oriuom / Alnilam

Thank you for your interest! Oriuom is an early-stage project. Bug reports,
rendering test cases (especially Persian/RTL pages), and focused pull requests
are very welcome.

## Before you start

- Read [`docs/02-architecture.md`](docs/02-architecture.md) and the current sprint in
  [`docs/06-sprint-0.md`](docs/06-sprint-0.md).
- For anything bigger than a bug fix, open an issue first so we can agree on the approach.

## Development checklist

```bash
source ~/.cargo/env            # if Rust was installed with rustup
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --release
cargo run --release -p oriuom-shell -- examples/rtl.html rtl.png --width 900
```

Rules the CI enforces or reviewers check:

- `#![forbid(unsafe_code)]` stays in every crate; no `unwrap()`/`expect()` in production paths.
- Measure, don't guess: performance-sensitive changes include before/after numbers
  (`oriuom-shell --bench`).
- Add a test for every bug fix. Rendering fixes should include a small HTML example.

## Contributor License Agreement (CLA)

Oriuom is **source-available**, not open source: it is published under the
[PolyForm Noncommercial License 1.0.0](LICENSE.md), and the owner, **zhufyer**, keeps full ownership of the project, including the right to offer
commercial licenses ([COMMERCIAL.md](COMMERCIAL.md)) and to change the license in
the future.

To keep that possible, **by submitting a contribution (pull request, patch, issue
attachment or any other material) you agree that:**

1. You wrote the contribution yourself, or otherwise have the right to submit it.
2. You grant zhufyer a perpetual, worldwide, irrevocable, royalty-free,
   non-exclusive license to use, copy, modify, sublicense, distribute and
   **relicense** your contribution under any terms, including commercial and
   proprietary ones. You also grant a matching patent license for any patent claims
   you hold that the contribution would infringe.
3. Alternatively, where the owner asks for it, you assign the copyright in the
   contribution to zhufyer.
4. You keep the right to use your own contribution as you like; you are not
   obliged to provide support for it.
5. Your contribution is provided "as is", without warranties.

Please add this line to your first pull request description:

> I have read CONTRIBUTING.md and agree to the Contributor License Agreement.

If you cannot agree to these terms, please do not submit code; issues and bug
reports are still welcome.

## Code of conduct

Be respectful, patient and constructive. Harassment of any kind is not tolerated.

---

### مشارکت (خلاصه‌ی فارسی)

با ارسال هر مشارکت (pull request و غیره) می‌پذیرید که آن را خودتان نوشته‌اید و به
مالک پروژه، zhufyer، اجازه‌ی دائمی و غیرقابل‌فسخ می‌دهید که آن را تحت هر
مجوزی، از جمله مجوز تجاری، استفاده و بازمجوزدهی کند. این کار مالکیت کامل پروژه را
نزد مالک حفظ می‌کند. پیش از ارسال، `cargo fmt`، `clippy` و `cargo test` را اجرا کنید.
