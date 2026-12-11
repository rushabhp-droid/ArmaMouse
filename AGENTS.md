# Repository Guidelines

## Project scope

ArmaMouse is a Rust/Iced desktop rewrite of `OfficialBinaries/Kreo ARMA.exe`, targeting native Wayland and X11 on Linux alongside declarative configuration (`config.toml`), a background `systemd --user` sync/notification daemon (`--daemon`), Arch packaging, and a Nix flake. Use REA to establish how the original binary works before implementing hardware or protocol behavior, and keep `OfficialBinaries/Kreo ARMA.exe` intact as the reference artifact.

## Reverse engineering with REA

Open the executable with REA’s `open_binary` and start with `inspect_artifact`. REA identifies the current reference as an x86 Windows PE (which unpacks/loads PE64 payloads such as `HIDUsb.dll` and `Kreo ARMA.exe`). Verify the baseline file digest with:

```bash
sha256sum 'OfficialBinaries/Kreo ARMA.exe'
```

Expected digest: `ecc317bfa9a69bf2f3be95631701ed2a0c0671e9486019ed8cb16acbdb235183`.

Investigate one user action or flash/command region at a time. Trace it from the relevant control or handler to its observable HID report/flash effect. Record the input, expected packet or flash bytes, REA evidence ID, and any unresolved questions. Confirm the behavior against the reference binary before turning it into protocol code or tests.

## Architecture & module layout

Keep application state, protocol encoding, configuration, and background sync independent of Iced UI widgets and event handlers (`src/main.rs`, `src/views.rs`) so unit and integration tests can exercise them directly without a windowing server:

- `src/sensor.rs`, `src/devices.rs`, `src/transport.rs`: HID interface matching (`0x3554:0xF511` wired, `0x3554:0xF512` wireless), PAW3395 DPI/polling encoding, and checksummed 17-byte flash/status protocol.
- `src/profile.rs`, `src/macros.rs`: 4 profile slots, customizable `gaming_preset`, button bindings, and atomic persistence (`profiles.json`, `macros.json`).
- `src/config.rs`: `config.toml` schema, validation, and layered resolution (`--config`, `ARMAMOUSE_CONFIG`, `/etc/armamouse/config.toml`, XDG user config).
- `src/service.rs`, `src/notify.rs`: `armamouse --daemon` polling/sync engine and desktop notification dispatcher (`notify-send` with `gdbus` D-Bus fallback).
- `tests/hardware_protocol.rs`: cross-module protocol and workspace round-trip tests against the mock flash simulator.

When adding or renaming configuration fields, update `src/config.rs`, [packaging/linux/config.example.toml](packaging/linux/config.example.toml), [examples/config.toml](examples/config.toml), [flake.nix](flake.nix), and [examples/flake.nix](examples/flake.nix) together, and keep matching validation and config tests green.

## Coding conventions & checks

Use four-space indentation, `snake_case` for functions and modules, and `UpperCamelCase` for types. Run checks from the repository root (`Cargo.toml`):

- `cargo fmt --check` — verify Rust formatting.
- `cargo clippy --locked --all-targets` — lint library, binary, and test targets.
- `cargo test --locked` — run unit tests (`src/`) and integration tests (`tests/`).
- `cargo run --locked` — build and launch the desktop UI (or `-- --daemon`, `--devices`, `--print-default-config`).
- When editing Nix or packaging files:
  - `nixfmt --check flake.nix examples/flake.nix`, `deadnix flake.nix examples/flake.nix`, `statix check flake.nix`, `statix check examples/flake.nix`
  - `nix --extra-experimental-features "nix-command flakes" build path:. --no-link`
  - `./scripts/build-packages.sh --distro arch` (also refreshes `dist/arch/`)

Note: When testing local Nix flake changes with `git+file:` or `.`, Nix only sees files tracked in Git (`git add` new files first, or use `path:.`).

## Commits and pull requests

Use short imperative commit subjects. For each ported feature, describe the original behavior, cite the supporting REA evidence IDs, and list the checks actually run. Include a screenshot for visible UI changes and clearly call out any behavior still needing verification on physical Kreo ARMA hardware or a live desktop session.
