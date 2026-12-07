{ lib, pkgs, ... }:
{
  # introdus.signal.enable = true;

  home.packages = lib.attrValues {
    inherit (pkgs.unstable)
      # discord
      vesktop
      #telegram-desktop
      #slack
      ;
  };
}
