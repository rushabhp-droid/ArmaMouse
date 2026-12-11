{
  description = "ArmaMouse — Wayland/X11 desktop configurator for Kreo ARMA gaming mice";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs =
    { self, nixpkgs }:
    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;
      cargoMeta = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package;

      runtimeLibsFor =
        pkgs: with pkgs; [
          libxkbcommon
          wayland
          vulkan-loader
          libGL
          libx11
          libxcursor
          libxi
          libxrandr
          libxcb
        ];

      mkArmamouse =
        pkgs:
        let
          runtimeLibs = runtimeLibsFor pkgs;
        in
        pkgs.rustPlatform.buildRustPackage {
          pname = cargoMeta.name;
          inherit (cargoMeta) version;

          src = pkgs.lib.cleanSourceWith {
            src = ./.;
            filter =
              path: type:
              let
                base = baseNameOf path;
              in
              (pkgs.lib.cleanSourceFilter path type)
              && base != "dist"
              && base != "target"
              && base != "OfficialBinaries";
          };

          cargoLock = {
            lockFile = ./Cargo.lock;
          };

          nativeBuildInputs = with pkgs; [
            makeWrapper
            pkg-config
          ];

          postInstall = ''
            install -Dm644 udev/70-armamouse.rules "$out/lib/udev/rules.d/70-armamouse.rules"
            install -Dm644 packaging/systemd/armamouse.service "$out/lib/systemd/user/armamouse.service"
            substituteInPlace "$out/lib/systemd/user/armamouse.service" \
              --replace-fail "/usr/bin/armamouse" "$out/bin/armamouse"
            install -Dm644 packaging/linux/armamouse.desktop "$out/share/applications/armamouse.desktop"
            install -Dm644 packaging/linux/armamouse.png "$out/share/icons/hicolor/256x256/apps/armamouse.png"
            install -Dm644 packaging/linux/armamouse.png "$out/share/pixmaps/armamouse.png"
            install -Dm644 README.md "$out/share/doc/armamouse/README.md"
            install -Dm644 packaging/linux/config.example.toml "$out/share/doc/armamouse/config.example.toml"
            install -Dm644 examples/config.toml "$out/share/doc/armamouse/examples/config.toml"
            install -Dm644 examples/flake.nix "$out/share/doc/armamouse/examples/flake.nix"
          '';

          postFixup = ''
            wrapProgram "$out/bin/armamouse" \
              --prefix LD_LIBRARY_PATH : "${pkgs.lib.makeLibraryPath runtimeLibs}" \
              --prefix PATH : "${pkgs.lib.makeBinPath [ pkgs.libnotify ]}"
          '';

          meta = with pkgs.lib; {
            description = "Desktop configurator for Kreo ARMA gaming mice (Wayland/X11, Iced)";
            homepage = "https://kreo-tech.com/products/arma-black-ultralight-gaming-mouse";
            mainProgram = "armamouse";
            platforms = platforms.linux;
          };
        };

      mkSettingsSupport =
        pkgs: lib:
        let
          tomlFormat = pkgs.formats.toml { };
          hexColorType = lib.types.strMatching "#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})";
          buttonActionType = lib.types.enum [
            "original"
            "left_click"
            "right_click"
            "wheel_click"
            "back"
            "forward"
            "scroll_up"
            "scroll_down"
            "dpi_cycle"
            "dpi_up"
            "dpi_down"
            "play_pause"
            "mute"
            "volume_up"
            "volume_down"
            "disabled"
          ];
          macroCommandType = lib.types.enum [
            "press"
            "release"
            "left_click"
            "right_click"
            "middle_click"
            "forward"
            "backward"
            "delay"
          ];
          profileSubmodule = lib.types.submodule {
            freeformType = tomlFormat.type;
            options = {
              rate_hz = lib.mkOption {
                type = lib.types.nullOr (
                  lib.types.enum [
                    125
                    250
                    500
                    1000
                    2000
                    4000
                    8000
                  ]
                );
                default = null;
                description = "Polling rate in Hz (125..8000).";
              };
              dpi = lib.mkOption {
                type = lib.types.nullOr (lib.types.listOf (lib.types.ints.between 50 32000));
                default = null;
                description = "Six hardware DPI stage values (50–26000 step 50 or 26100–32000 step 100).";
              };
              active_stage = lib.mkOption {
                type = lib.types.nullOr (lib.types.ints.between 1 6);
                default = null;
                description = "Active DPI stage (1..6).";
              };
              lift_off = lib.mkOption {
                type = lib.types.nullOr (
                  lib.types.enum [
                    "0.7mm"
                    "1mm"
                    "2mm"
                  ]
                );
                default = null;
                description = "PAW3395 lift-off distance.";
              };
              debounce = lib.mkOption {
                type = lib.types.nullOr (lib.types.ints.between 0 11);
                default = null;
                description = "Key response / debounce level (0..11).";
              };
              motion_sync = lib.mkOption {
                type = lib.types.nullOr lib.types.bool;
                default = null;
                description = "Enable sensor Motion Sync.";
              };
              angle_snapping = lib.mkOption {
                type = lib.types.nullOr lib.types.bool;
                default = null;
                description = "Enable hardware angle snapping.";
              };
              ripple_control = lib.mkOption {
                type = lib.types.nullOr lib.types.bool;
                default = null;
                description = "Enable high-DPI ripple control.";
              };
              buttons = lib.mkOption {
                type = lib.types.nullOr (
                  lib.types.either (lib.types.listOf buttonActionType) (lib.types.attrsOf buttonActionType)
                );
                default = null;
                description = "Button bindings as a 6-element list or attrset keyed by m1..m6.";
              };
            };
          };
          mkColorOpt =
            desc:
            lib.mkOption {
              type = lib.types.nullOr hexColorType;
              default = null;
              description = desc;
            };
          settingsSubmodule = lib.types.submodule {
            freeformType = tomlFormat.type;
            options = {
              app = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    start_page = lib.mkOption {
                      type = lib.types.nullOr (
                        lib.types.enum [
                          "sensor"
                          "buttons"
                          "macros"
                          "device"
                        ]
                      );
                      default = null;
                      description = "Initial UI page opened on launch.";
                    };
                    active_profile = lib.mkOption {
                      type = lib.types.nullOr (
                        lib.types.either (lib.types.enum [
                          "1"
                          "2"
                          "3"
                          "4"
                          "gaming"
                        ]) (lib.types.ints.between 1 4)
                      );
                      default = null;
                      description = "Startup profile ('1'..'4', 1..4, or 'gaming').";
                    };
                    preferred_connection = lib.mkOption {
                      type = lib.types.nullOr (
                        lib.types.enum [
                          "any"
                          "wired"
                          "wireless"
                        ]
                      );
                      default = null;
                      description = "Preferred interface when both wired and wireless interfaces exist.";
                    };
                    auto_read_on_connect = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Automatically read mouse settings upon interface detection.";
                    };
                    auto_apply_on_connect = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Automatically apply active profile upon interface detection.";
                    };
                    save_local_changes = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Persist interactive UI changes to XDG config files.";
                    };
                    hardware_slot = lib.mkOption {
                      type = lib.types.nullOr (lib.types.ints.between 1 4);
                      default = null;
                      description = "Onboard hardware profile slot (1..4) to switch to on connect.";
                    };
                  };
                };
                default = { };
                description = "Application startup and hardware synchronization options.";
              };
              window = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    width = lib.mkOption {
                      type = lib.types.nullOr lib.types.number;
                      default = null;
                      description = "Initial window width in logical pixels.";
                    };
                    height = lib.mkOption {
                      type = lib.types.nullOr lib.types.number;
                      default = null;
                      description = "Initial window height in logical pixels.";
                    };
                    min_width = lib.mkOption {
                      type = lib.types.nullOr lib.types.number;
                      default = null;
                      description = "Minimum window width in logical pixels.";
                    };
                    min_height = lib.mkOption {
                      type = lib.types.nullOr lib.types.number;
                      default = null;
                      description = "Minimum window height in logical pixels.";
                    };
                    resizable = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Allow resizing the window.";
                    };
                    decorations = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Enable window decorations / titlebar.";
                    };
                  };
                };
                default = { };
                description = "Window geometry and decoration settings.";
              };
              theme = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    background = mkColorOpt "Canvas background color (#RRGGBB or #RRGGBBAA).";
                    header = mkColorOpt "Header bar background color.";
                    card = mkColorOpt "Card background color.";
                    surface = mkColorOpt "Control surface background color.";
                    surface_hover = mkColorOpt "Control hover surface color.";
                    primary_wash = mkColorOpt "Selected/accent wash background color.";
                    danger_wash = mkColorOpt "Danger button background color.";
                    border_subtle = mkColorOpt "Subtle border color.";
                    border_strong = mkColorOpt "Focused/strong border color.";
                    border_danger = mkColorOpt "Danger border color.";
                    primary = mkColorOpt "Primary accent color.";
                    on_primary = mkColorOpt "Foreground text color on primary buttons.";
                    text = mkColorOpt "Primary text color.";
                    text_muted = mkColorOpt "Secondary/muted text color.";
                    success = mkColorOpt "Success indicator palette color.";
                    warning = mkColorOpt "Warning banner/text color.";
                    danger = mkColorOpt "Error/danger text color.";
                  };
                };
                default = { };
                description = "UI theme hex color overrides.";
              };
              profiles = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    "1" = lib.mkOption {
                      type = lib.types.nullOr profileSubmodule;
                      default = null;
                      description = "Profile slot 1 overrides.";
                    };
                    "2" = lib.mkOption {
                      type = lib.types.nullOr profileSubmodule;
                      default = null;
                      description = "Profile slot 2 overrides.";
                    };
                    "3" = lib.mkOption {
                      type = lib.types.nullOr profileSubmodule;
                      default = null;
                      description = "Profile slot 3 overrides.";
                    };
                    "4" = lib.mkOption {
                      type = lib.types.nullOr profileSubmodule;
                      default = null;
                      description = "Profile slot 4 overrides.";
                    };
                  };
                };
                default = { };
                description = "Per-slot overrides for local profiles 1..4.";
              };
              gaming_preset = lib.mkOption {
                type = lib.types.nullOr profileSubmodule;
                default = null;
                description = "Customizable Gaming Preset defaults and overrides.";
              };
              macros = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    overwrite_existing = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Overwrite local macros with matching names on boot.";
                    };
                    sequences = lib.mkOption {
                      type = lib.types.nullOr (
                        lib.types.listOf (
                          lib.types.submodule {
                            options = {
                              name = lib.mkOption {
                                type = lib.types.str;
                                description = "Unique macro sequence name.";
                              };
                              steps = lib.mkOption {
                                type = lib.types.listOf (
                                  lib.types.submodule {
                                    options = {
                                      command = lib.mkOption {
                                        type = macroCommandType;
                                        description = "Macro action command.";
                                      };
                                      argument = lib.mkOption {
                                        type = lib.types.nullOr lib.types.str;
                                        default = null;
                                        description = "Key name or delay duration in milliseconds.";
                                      };
                                    };
                                  }
                                );
                                default = [ ];
                                description = "Ordered macro sequence steps.";
                              };
                            };
                          }
                        )
                      );
                      default = null;
                      description = "Declarative macro sequences loaded on launch.";
                    };
                  };
                };
                default = { };
                description = "Macro editor settings and predefined sequences.";
              };
              service = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    poll_interval_secs = lib.mkOption {
                      type = lib.types.nullOr lib.types.ints.positive;
                      default = null;
                      description = "Polling interval in seconds for the systemd background daemon.";
                    };
                    sync_mode = lib.mkOption {
                      type = lib.types.nullOr (
                        lib.types.enum [
                          "apply"
                          "read"
                        ]
                      );
                      default = null;
                      description = "Sync direction ('apply' writes config to mouse; 'read' captures mouse state into profiles.json).";
                    };
                    sync_on_config_change = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Reload and sync automatically when config.toml or profiles.json changes on disk.";
                    };
                  };
                };
                default = { };
                description = "Background systemd sync daemon settings.";
              };
              notifications = lib.mkOption {
                type = lib.types.submodule {
                  freeformType = tomlFormat.type;
                  options = {
                    low_battery = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Enable low-battery desktop notifications.";
                    };
                    low_battery_threshold = lib.mkOption {
                      type = lib.types.nullOr (lib.types.ints.between 1 99);
                      default = null;
                      description = "Battery percentage threshold for low-battery alerts.";
                    };
                    critical_battery_threshold = lib.mkOption {
                      type = lib.types.nullOr (lib.types.ints.between 1 99);
                      default = null;
                      description = "Battery percentage threshold for critical-urgency alerts.";
                    };
                    low_battery_cooldown_secs = lib.mkOption {
                      type = lib.types.nullOr lib.types.ints.unsigned;
                      default = null;
                      description = "Minimum seconds between repeated low-battery alerts (0 = once per discharge cycle).";
                    };
                    profile_change = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Notify when active profile or onboard hardware slot changes.";
                    };
                    connection_change = lib.mkOption {
                      type = lib.types.nullOr lib.types.bool;
                      default = null;
                      description = "Notify when mouse connects, sleeps, or disconnects.";
                    };
                  };
                };
                default = { };
                description = "Desktop notification preferences for the background service.";
              };
            };
          };
          stripNulls =
            value:
            if lib.isAttrs value && !lib.isDerivation value then
              let
                filtered = lib.filterAttrs (_: v: v != null) (lib.mapAttrs (_: stripNulls) value);
              in
              lib.filterAttrs (_: v: !(lib.isAttrs v && v == { })) filtered
            else if lib.isList value then
              map stripNulls value
            else
              value;
        in
        {
          inherit tomlFormat settingsSubmodule stripNulls;
        };
    in
    {
      packages = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          armamouse = mkArmamouse pkgs;
        in
        {
          inherit armamouse;
          default = armamouse;
        }
      );

      apps = forAllSystems (system: {
        armamouse = {
          type = "app";
          program = nixpkgs.lib.getExe self.packages.${system}.armamouse;
        };
        default = self.apps.${system}.armamouse;
      });

      overlays.default = _final: prev: {
        armamouse = self.packages.${prev.stdenv.hostPlatform.system}.armamouse;
      };

      nixosModules = {
        armamouse =
          {
            config,
            lib,
            pkgs,
            ...
          }:
          let
            cfg = config.programs.armamouse;
            support = mkSettingsSupport pkgs lib;
            cleanSettings = support.stripNulls cfg.settings;
          in
          {
            options.programs.armamouse = {
              enable = lib.mkEnableOption "ArmaMouse configurator, Kreo ARMA udev rules, and system config";
              package = lib.mkOption {
                type = lib.types.package;
                default = self.packages.${pkgs.stdenv.hostPlatform.system}.armamouse;
                defaultText = lib.literalExpression "inputs.armamouse.packages.\${pkgs.stdenv.hostPlatform.system}.armamouse";
                description = "The ArmaMouse package to install.";
              };
              settings = lib.mkOption {
                type = support.settingsSubmodule;
                default = { };
                description = "Declarative ArmaMouse configuration written to /etc/armamouse/config.toml.";
              };
              service.enable = lib.mkEnableOption "ArmaMouse systemd user sync and notification service";
            };

            config = lib.mkIf cfg.enable {
              environment.systemPackages = [ cfg.package ];
              services.udev.packages = [ cfg.package ];
              environment.etc."armamouse/config.toml" = lib.mkIf (cleanSettings != { }) {
                source = support.tomlFormat.generate "armamouse-config.toml" cleanSettings;
              };
              systemd.user.services.armamouse = lib.mkIf cfg.service.enable {
                description = "ArmaMouse hardware sync and battery notification service";
                wantedBy = [ "graphical-session.target" ];
                partOf = [ "graphical-session.target" ];
                after = [ "graphical-session.target" ];
                serviceConfig = {
                  ExecStart = "${lib.getExe cfg.package} --daemon";
                  Restart = "on-failure";
                  RestartSec = 5;
                };
              };
            };
          };
        default = self.nixosModules.armamouse;
      };

      homeManagerModules = {
        armamouse =
          {
            config,
            lib,
            pkgs,
            ...
          }:
          let
            cfg = config.programs.armamouse;
            support = mkSettingsSupport pkgs lib;
            cleanSettings = support.stripNulls cfg.settings;
          in
          {
            options.programs.armamouse = {
              enable = lib.mkEnableOption "ArmaMouse configurator and user config.toml";
              package = lib.mkOption {
                type = lib.types.package;
                default = self.packages.${pkgs.stdenv.hostPlatform.system}.armamouse;
                defaultText = lib.literalExpression "inputs.armamouse.packages.\${pkgs.stdenv.hostPlatform.system}.armamouse";
                description = "The ArmaMouse package to install.";
              };
              settings = lib.mkOption {
                type = support.settingsSubmodule;
                default = { };
                description = "Declarative ArmaMouse configuration written to ~/.config/ArmaMouse/config.toml.";
              };
              service.enable = lib.mkEnableOption "ArmaMouse systemd user sync and notification service";
            };

            config = lib.mkIf cfg.enable {
              home.packages = [ cfg.package ];
              xdg.configFile."ArmaMouse/config.toml" = lib.mkIf (cleanSettings != { }) {
                source = support.tomlFormat.generate "armamouse-config.toml" cleanSettings;
              };
              systemd.user.services.armamouse = lib.mkIf cfg.service.enable {
                Unit = {
                  Description = "ArmaMouse hardware sync and battery notification service";
                  PartOf = [ "graphical-session.target" ];
                  After = [ "graphical-session.target" ];
                };
                Service = {
                  ExecStart = "${lib.getExe cfg.package} --daemon";
                  Restart = "on-failure";
                  RestartSec = 5;
                };
                Install.WantedBy = [ "graphical-session.target" ];
              };
            };
          };
        default = self.homeManagerModules.armamouse;
      };

      devShells = forAllSystems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          runtimeLibs = runtimeLibsFor pkgs;
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              cargo
              rustc
              rustfmt
              clippy
              pkg-config
            ];
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
          };
        }
      );

      checks = forAllSystems (system: {
        armamouse = self.packages.${system}.armamouse;
      });

      formatter = forAllSystems (system: nixpkgs.legacyPackages.${system}.nixfmt);
    };
}
