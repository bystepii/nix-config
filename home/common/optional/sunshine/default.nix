{ pkgs, ... }:
{
  home.packages = [ pkgs.sunshine ];

  # The wlr backend matches the Wayland output name, i.e. the niri
  # `create-virtual` output in hosts/nixos/jade/niri/outputs.kdl.
  xdg.configFile."sunshine/sunshine.conf".text = ''
    capture = wlr
    output_name = sunshine
  '';

  # WAYLAND_DISPLAY comes from niri --session via the systemd user environment.
  systemd.user.services.sunshine = {
    Unit = {
      Description = "Sunshine game stream host";
      After = [ "graphical-session.target" ];
      PartOf = [ "graphical-session.target" ];
    };
    Install.WantedBy = [ "graphical-session.target" ];
    Service = {
      ExecStart = "${pkgs.sunshine}/bin/sunshine";
      Restart = "on-failure";
    };
  };
}
