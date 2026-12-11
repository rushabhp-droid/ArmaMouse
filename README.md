# ArmaMouse

ArmaMouse is a Rust desktop rewrite of `OfficialBinaries/Kreo ARMA.exe`, built with Iced.

It supports 4 local profile slots plus a customizable **Gaming Preset** (defaulting to low-latency PAW3395 settings: `8000 Hz` polling rate, `[800, 1600, 3200, 6400, 16000, 26000]` DPI with stage 2 / `1600` active, `0.7mm` lift-off distance, level-`0` debounce, motion sync / angle snapping / ripple control disabled, and standard 6-button bindings—editable in-app or via `[gaming_preset]` in `config.toml`), macro recording/editing, USB HID interface discovery (`0x3554:0xF511` wired / `0x3554:0xF512` wireless, control interface 1 / Col05), and bidirectional hardware synchronization for sensor, button, status, profile slot, and factory reset commands.

## Run locally

With Rust and Cargo installed, run `cargo run --locked` from the repository root. The UI uses Iced with native Wayland (`wayland`) and X11 (`x11`) support, GPU-accelerated rendering via `wgpu`, a `tiny-skia` software fallback, an embedded Kreo ARMA window icon (`packaging/linux/armamouse.png`), and Linux desktop integration (`application_id = "armamouse"`, matching `packaging/linux/armamouse.desktop`).

CLI flags:

- `--daemon`: run the background sync and desktop notification service (`[service]` & `[notifications]` sections).
- `--devices`: list detected ARMA control interfaces and exit.
- `--config <path>`: load configuration from `<path>` (overrides `ARMAMOUSE_CONFIG` and default config paths).
- `--print-default-config`: print the bundled default `config.toml` template to stdout.
- `-h`, `--help`: print CLI usage information.

Run `cargo test --locked`, `cargo fmt --check`, and `cargo clippy --locked --all-targets` to verify changes.

### Packaging for Linux distros

Generate Linux packages using the distro build script (currently supporting Arch Linux):

```bash
./scripts/build-packages.sh --distro arch
```

Supported script options: `-d`/`--distro <name>` (repeatable or comma-separated), `-a`/`--all` (default), `-l`/`--list`, `-o`/`--output-dir <dir>` (default: `./dist`), `--skip-checks` (`makepkg --nocheck`), and `-h`/`--help`.

Built Arch packages are written to `dist/arch/` (install on Arch Linux / CachyOS with `sudo pacman -U dist/arch/armamouse-*.pkg.tar.zst`, which also installs `udev/70-armamouse.rules`, `armamouse.service`, `armamouse.desktop`, the `armamouse` icon, `README.md`, and `config.example.toml`).

### Systemd User Service & Notifications

ArmaMouse includes a user-level systemd service (`armamouse.service` -> `armamouse --daemon`) that keeps the mouse synchronized with your config and dispatches desktop notifications (via `notify-send` / D-Bus) for low/critical battery levels and active profile or onboard slot switches:

```bash
systemctl --user enable --now armamouse.service
```

Configure polling interval, sync direction (`apply` or `read`), battery thresholds, cooldown, and notification toggles under `[service]` and `[notifications]` in `config.toml` or `programs.armamouse.settings`.

### Configuration (`config.toml`)

Every application, window, theme, profile, Gaming Preset, and macro setting can be customized declaratively via `config.toml`. Resolution order:

1. `--config <path>` (if passed)
2. `ARMAMOUSE_CONFIG` environment variable (if non-empty)
3. Layered merge of `/etc/armamouse/config.toml` (system-wide / NixOS config) followed by `~/.config/ArmaMouse/config.toml` (user overrides, deep-merged on top of system config; respects `$XDG_CONFIG_HOME` on Linux)

Generate a starter configuration file with:

```bash
mkdir -p ~/.config/ArmaMouse
armamouse --print-default-config > ~/.config/ArmaMouse/config.toml
```

See [packaging/linux/config.example.toml](packaging/linux/config.example.toml) for the minimal template, or [examples/config.toml](examples/config.toml) for a complete example populating every option across `[app]`, `[window]`, `[theme]`, `[profiles.1]`..`[profiles.4]`, `[gaming_preset]`, and `[macros]`.

### NixOS / Nix Flake

The flake supports `x86_64-linux` and `aarch64-linux` and exports `packages.{armamouse,default}`, `apps.{armamouse,default}`, `overlays.default`, `nixosModules.{armamouse,default}`, `homeManagerModules.{armamouse,default}`, `devShells.default`, `checks.armamouse`, and `formatter`.

Both `nixosModules.default` and `homeManagerModules.default` expose `programs.armamouse.enable`, `programs.armamouse.package`, and `programs.armamouse.settings`:

```nix
{
  inputs.armamouse.url = "path:/path/to/ArmaMouse"; # or github:<owner>/ArmaMouse

  outputs = { nixpkgs, armamouse, ... }: {
    nixosConfigurations.my-host = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        armamouse.nixosModules.default
        {
          programs.armamouse = {
            enable = true;
            # package = armamouse.packages.x86_64-linux.armamouse; # optional override
            settings = {
              app = {
                start_page = "sensor";
                active_profile = "gaming";
                auto_apply_on_connect = true;
              };
              gaming_preset = {
                rate_hz = 1000;
                dpi = [ 800 1600 3200 6400 16000 26000 ];
                active_stage = 2;
                lift_off = "0.7mm";
                debounce = 0;
                motion_sync = false;
                angle_snapping = false;
                ripple_control = false;
              };
            };
          };
        }
      ];
    };
  };
}
```

On NixOS, `programs.armamouse.enable` installs the package and udev rules and writes `settings` to `/etc/armamouse/config.toml` (add `programs.armamouse.service.enable = true;` to enable the `armamouse` systemd user service). On Home Manager, `armamouse.homeManagerModules.default` installs the package, optional user service (`service.enable = true`), and writes `settings` to `~/.config/ArmaMouse/config.toml`. See [examples/flake.nix](examples/flake.nix) for a full NixOS and Home Manager configuration with every available option populated. You can also run or install the package directly (`nix run path:.` or `nix profile install path:.`), or enter a development shell with `nix develop path:.`. Note: when referencing a local Git checkout with `git+file:` or `.`, ensure new/modified files are tracked in Git (`git add`), or use `path:.`.

### Linux hidraw permissions

On Linux, `/dev/hidraw*` nodes default to `0600` (root-only). Install the included udev rule (numbered before `73-seat-late.rules` so `systemd-logind`'s `uaccess` builtin runs) so desktop sessions can read and write the Kreo ARMA control interface:

```bash
sudo cp udev/70-armamouse.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=hidraw
```

## Reference behavior & REA evidence

`OfficialBinaries/Kreo ARMA.exe` (`sha256: ecc317bfa9a69bf2f3be95631701ed2a0c0671e9486019ed8cb16acbdb235183`) was inspected with REA (`ev_6ab96a649b1861d925f86939f99743d13efe29c1a1d47a5087c39111c7eac2b8`, `ev_33c7c647beab709cb79bbdab28fb4018b9673f8fbff94d0d5747b99914c015ad`, `ev_fa8b4b2aa53b02de2ded963f268c4cdb31202076908fb48fbf3ac1d6902110ae`), and the call-decoded PE64 payloads `HIDUsb.dll` (`sha256: c9b463dd4cbff3bcb752a46c50d16f2cf9f69bc60eecab77dc27411e3f37306d`, `ev_a07398a87614be8c123b9c3260af1bb8e04eca287066433d081df746988da13a`, `ev_123ce036ed9ce34614eac09a7d435fa51cbcd622fa13b7a34384d1393e4f65f5`) and `Kreo ARMA.exe` (`sha256: 982d07c50c5676f797836ed1d31b0e010c190044cea15c45ddbf88b053274d3b`, `ev_e7415d79e2aaf9c9aec73775faf67fead5749779e7d005de115c0a653b15e211`) established the protocol details below:

- **HID report framing**: 17-byte reports starting with report ID `0x08`, command at byte `1`, big-endian 16-bit flash address at bytes `3..5`, payload length at byte `5`, data starting at byte `6`, and trailing checksum `0x55 - sum(bytes[0..16])` at byte `16`. Flash payload fields include an inner checksum `0x55 - sum(payload)`.
- **Device commands**: `0x03` online query, `0x04` battery level & charging flag, `0x07` write flash (echoes all 17 bytes), `0x08` read flash (`0x00..0xd8` in 10-byte chunks), `0x09` factory reset, `0x0e` read active hardware slot, `0x0f` set active hardware slot (`0..=3`), and `0x12` read firmware version.
- **Sensor & filter flash map**: `0x00` polling rate (`125->8`, `250->4`, `500->2`, `1000->1`, `2000->16`, `4000->32`, `8000->64`), `0x02` stage count, `0x04` active DPI stage (`0..=5`), `0x0a` lift-off distance (`3=0.7mm`, `1=1mm`, `2=2mm`), `0x0c + i*4` PAW3395 `(xDPI, yDPI, DPIex)` stages (`50..=26000` step 50; `26100..=32000` step 100 with `DPIex |= 0x11`), `0xa9` debounce index (`0..=11`), `0xab` motion sync, `0xaf` angle snapping, and `0xb1` ripple control.
- **Button assignments & media shortcuts**: `0x60 + i*4` stores `[type, param1, param2]` for mouse clicks, DPI switches, scroll directions, disable, and multimedia (`type=5`) referencing 2-event Consumer Control packets at `0x100 + i*0x20`.

### Pending hardware features

- Hardware macro upload (`0x300 + i*0x180`), DPI stage RGB LED / light strip controls (`0x2c..`, `0x4c..0x53`, `0xa0..0xa8`), and sensor sleep / power-saving mode controls (`0xb5..0xba`) still remain local-only or unimplemented.
- All protocol behaviors are currently verified against unit/integration mock simulators; verification against physical Kreo ARMA hardware over USB/2.4 GHz is still needed on attached hardware.
