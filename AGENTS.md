# Repository Guidelines

## Project scope

ArmaMouse is a Rust rewrite of the application distributed as `OfficialBinaries/Kreo ARMA.exe`, with a modern desktop UI. Use REA to establish how the original works before implementing its behavior. Keep the executable intact as the reference for future comparisons.

## Reverse engineering with REA

Open the executable with REA’s `open_binary` and start with `inspect_artifact`. REA identifies the current reference as an x86 Windows PE. To verify that you are analyzing the same build, run `sha256sum 'OfficialBinaries/Kreo ARMA.exe'` and compare the digest with `ecc317bfa9a69bf2f3be95631701ed2a0c0671e9486019ed8cb16acbdb235183`.

Investigate one user action at a time. Trace it from the relevant control or handler to its observable result. Record the input, expected output, REA evidence ID, and any unresolved questions. A label can help locate a control. Confirm its effect before using it as the basis for a test.

## Rust implementation and UI

The checkout has no Cargo manifest yet. When adding the crate, keep application behavior independent of UI event handlers so tests can exercise it directly. Use verified behavior to define what each control does. The new UI can change layout and navigation while preserving those outcomes.

Use four-space indentation, `snake_case` for functions and modules, and `UpperCamelCase` for types. Once the crate exists, run these commands from its root.

- `cargo run` builds and launches the application.
- `cargo test` runs the tests. Put focused unit tests beside the implementation and cross-module behavior tests in `tests/`.
- `cargo fmt --check` checks formatting. `cargo clippy --all-targets` checks for common Rust mistakes.

## Commits and pull requests

Use short imperative commit subjects. For each ported feature, describe the original behavior, cite the supporting REA evidence, and list the checks performed. Include a screenshot for visible UI changes and identify any behavior that still needs verification.
