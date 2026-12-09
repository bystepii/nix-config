{ lib, ... }:
{
  imports = (
    map lib.custom.relativeToRoot (
      [
        # ========== Required modules ==========
        "home/common/core"
        "home/stepii/common"
      ]
      ++
        # ========== Optional modules ==========
        (map (f: "home/common/optional/${f}") [
          "desktops/niri"
          "desktops/services/kanshi.nix"
          "desktops/noctalia"
          "gaming/"
          "networking/protonvpn.nix"
          "extrabrowsers"
          "comms/"
          "kitty.nix"
          "yazi.nix"
          "development"
          "agents/"
          "opencode/"
          "introdus-xdg.nix"
          "sops.nix"
          "keepassxc"
          "sunshine"
          "docker.nix"
        ])
    )
  );

  # home = {
  #   stateVersion = "23.05";
  #   homeDirectory = "/home/stepii";
  #   username = "stepii";
  # };
}
