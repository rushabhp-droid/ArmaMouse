{
  description = "Example NixOS + Home Manager configuration with all ArmaMouse options";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    home-manager = {
      url = "github:nix-community/home-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # Point to github:<owner>/ArmaMouse or a local path/git checkout
    armamouse.url = "path:..";
  };

  outputs =
    {
      nixpkgs,
      home-manager,
      armamouse,
      ...
    }:
    let
      fullSettings = {
        app = {
          # "sensor" | "buttons" | "macros" | "device"
          start_page = "sensor";
          # "1" | "2" | "3" | "4" | 1..4 | "gaming"
          active_profile = "gaming";
          # "any" | "wired" | "wireless"
          preferred_connection = "any";
          auto_read_on_connect = false;
          auto_apply_on_connect = true;
          save_local_changes = true;
          # Onboard mouse flash slot: 1..4
          hardware_slot = 1;
        };

        window = {
          width = 1120;
          height = 760;
          min_width = 820;
          min_height = 580;
          resizable = true;
          decorations = true;
        };

        theme = {
          background = "#0f141a";
          header = "#0a0e15";
          card = "#181c23";
          surface = "#1c2027";
          surface_hover = "#262a32";
          primary_wash = "#162b28";
          danger_wash = "#3a181d";
          border_subtle = "#262f3c";
          border_strong = "#354152";
          border_danger = "#7c2d36";
          primary = "#5ce0b8";
          on_primary = "#00382a";
          text = "#dfe2ec";
          text_muted = "#8e9bae";
          success = "#7bfdd3";
          warning = "#ffbd73";
          danger = "#ffb4ab";
        };

        gaming_preset = {
          # 125 | 250 | 500 | 1000 | 2000 | 4000 | 8000
          rate_hz = 1000;
          # 6 values: 50..26000 (step 50) or 26100..32000 (step 100)
          dpi = [
            800
            1600
            3200
            6400
            16000
            26000
          ];
          # 1..6
          active_stage = 2;
          # "0.7mm" | "1mm" | "2mm"
          lift_off = "0.7mm";
          # 0..11
          debounce = 0;
          motion_sync = false;
          angle_snapping = false;
          ripple_control = false;
          # 6-element list form:
          buttons = [
            "left_click"
            "right_click"
            "wheel_click"
            "back"
            "forward"
            "dpi_cycle"
          ];
        };

        profiles = {
          "1" = {
            rate_hz = 1000;
            dpi = [
              800
              1200
              2400
              10000
              16000
              26000
            ];
            active_stage = 1;
            lift_off = "1mm";
            debounce = 2;
            motion_sync = false;
            angle_snapping = false;
            ripple_control = false;
            buttons = [
              "left_click"
              "right_click"
              "wheel_click"
              "back"
              "forward"
              "dpi_cycle"
            ];
          };
          "2" = {
            rate_hz = 4000;
            dpi = [
              400
              800
              1600
              3200
              6400
              12800
            ];
            active_stage = 2;
            lift_off = "0.7mm";
            debounce = 0;
            motion_sync = true;
            angle_snapping = false;
            ripple_control = false;
            # Attrset form (m1..m6 or button_1..button_6):
            buttons = {
              m1 = "left_click";
              m2 = "right_click";
              m3 = "wheel_click";
              m4 = "back";
              m5 = "forward";
              m6 = "dpi_cycle";
            };
          };
          "3" = {
            rate_hz = 500;
            dpi = [
              800
              1600
              2400
              3200
              4800
              6400
            ];
            active_stage = 2;
            lift_off = "2mm";
            debounce = 8;
            motion_sync = false;
            angle_snapping = false;
            ripple_control = false;
            buttons = {
              m4 = "volume_down";
              m5 = "volume_up";
              m6 = "play_pause";
            };
          };
          "4" = {
            rate_hz = 250;
            dpi = [
              800
              1200
              1600
              2400
              3200
              4800
            ];
            active_stage = 1;
            lift_off = "1mm";
            debounce = 6;
            motion_sync = false;
            angle_snapping = true;
            ripple_control = true;
            buttons = {
              button_4 = "disabled";
              button_5 = "disabled";
              button_6 = "mute";
            };
          };
        };

        macros = {
          overwrite_existing = true;
          sequences = [
            {
              name = "Copy";
              steps = [
                {
                  command = "press";
                  argument = "Control";
                }
                {
                  command = "press";
                  argument = "c";
                }
                {
                  command = "delay";
                  argument = "20";
                }
                {
                  command = "release";
                  argument = "c";
                }
                {
                  command = "release";
                  argument = "Control";
                }
              ];
            }
            {
              name = "DoubleClick";
              steps = [
                { command = "left_click"; }
                {
                  command = "delay";
                  argument = "25";
                }
                { command = "left_click"; }
              ];
            }
          ];
        };

        service = {
          poll_interval_secs = 5;
          # "apply" | "read"
          sync_mode = "apply";
          sync_on_config_change = true;
        };

        notifications = {
          low_battery = true;
          low_battery_threshold = 20;
          critical_battery_threshold = 10;
          low_battery_cooldown_secs = 900;
          profile_change = true;
          connection_change = false;
        };
      };
    in
    {
      # Option A: System-wide NixOS module (writes /etc/armamouse/config.toml + udev rules)
      nixosConfigurations.my-nixos-host = nixpkgs.lib.nixosSystem {
        system = "x86_64-linux";
        modules = [
          armamouse.nixosModules.default
          (
            { pkgs, ... }:
            {
              programs.armamouse = {
                enable = true;
                package = armamouse.packages.${pkgs.stdenv.hostPlatform.system}.armamouse;
                service.enable = true;
                settings = fullSettings;
              };
            }
          )
        ];
      };

      # Option B: Home Manager module (writes ~/.config/ArmaMouse/config.toml)
      homeConfigurations."user@my-host" = home-manager.lib.homeManagerConfiguration {
        pkgs = nixpkgs.legacyPackages.x86_64-linux;
        modules = [
          armamouse.homeManagerModules.default
          {
            home = {
              username = "user";
              homeDirectory = "/home/user";
              stateVersion = "25.05";
            };
            programs.armamouse = {
              enable = true;
              service.enable = true;
              settings = fullSettings;
            };
          }
        ];
      };
    };
}
