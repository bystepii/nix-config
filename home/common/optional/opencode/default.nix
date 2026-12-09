{
  pkgs,
  config,
  lib,
  inputs,
  osConfig,
  ...
}:
let
  sopsFolder = (toString inputs.nix-secrets) + "/sops";
  # One bot per host: Telegram allows a single getUpdates consumer per token,
  # and both bots post into the same group.
  telegramToken =
    {
      onyx = "steward/onyx-telegram-token";
      jade = "steward/jade-telegram-token";
    }
    .${osConfig.hostSpec.hostName}
      or (throw "no steward bot token for host ${osConfig.hostSpec.hostName}");
in
{
  programs.opencode = {
    enable = true;
    package =
      # shortcut: hash pinned for anomalyco/opencode adc958a; upstream's nix/hashes.json
      # is stale, drop this once they commit fresh hashes.
      let
        oc = inputs.opencode.packages.${pkgs.stdenv.hostPlatform.system}.opencode;
      in
      oc.override {
        node_modules = oc.node_modules.override {
          hash = "sha256-a/ywqCM2zDe9l/otOtD+sap5uxYa3DjOotpPiZeEXp4=";
        };
      };
    # package = inputs.opencode.packages.${pkgs.stdenv.hostPlatform.system}.opencode;

    context = ../agents/AGENTS.md;
    agents = ./agents;
    commands = ./commands;

    settings = import ./settings.nix { inherit config lib; };

    web = {
      enable = true;
      extraArgs = [
        "--service"
        "--hostname"
        "0.0.0.0"
        "--port"
        "13420"
      ];
      environmentFile = config.sops.templates."opencode-web.env".path;
    };
  };

  xdg.configFile."newproj/templates".source = ./templates;

  home.packages = [
    # Orca is the desktop UI (D025). Swap the Paseo lines back in if Orca
    # fails the GUI test.
    pkgs.orca-ide
    # pkgs.unstable.paseo
    # pkgs.unstable.paseo.desktop
    pkgs.agent-stack
    pkgs.kubectl-ro
    pkgs.pi-ro
  ];

  sops.secrets = {
    ${telegramToken} = {
      sopsFile = "${sopsFolder}/shared.yaml";
    };
    "steward/telegram-chat-id" = {
      sopsFile = "${sopsFolder}/shared.yaml";
    };
    "steward/telegram-owner-id" = {
      sopsFile = "${sopsFolder}/shared.yaml";
    };
    "opencode/server-password" = {
      sopsFile = "${sopsFolder}/shared.yaml";
    };
  };

  sops.templates."steward.env".content = ''
    TELEGRAM_BOT_TOKEN=${config.sops.placeholder.${telegramToken}}
    TELEGRAM_CHAT_ID=${config.sops.placeholder."steward/telegram-chat-id"}
    TELEGRAM_OWNER_ID=${config.sops.placeholder."steward/telegram-owner-id"}
  '';

  sops.templates."opencode-web.env".content = ''
    OPENCODE_SERVER_PASSWORD=${config.sops.placeholder."opencode/server-password"}
  '';

  # Service descriptor read by agentctl and steward; opencode itself rewrites it
  # when `opencode service set` or `opencode pair` runs, so activation wins.
  sops.templates."opencode-service.json" = {
    content = lib.toJSON {
      hostname = "0.0.0.0";
      port = 13420;
      password = config.sops.placeholder."opencode/server-password";
    };
    path = "${config.home.homeDirectory}/.config/opencode/service-prod.json";
    mode = "0600";
  };

  systemd.user.services.steward = {
    Unit = {
      Description = "OpenCode steward Telegram bridge";
      After = [ "sops-nix.service" ];
      Wants = [ "sops-nix.service" ];
    };
    Service = {
      ExecStart = "${pkgs.agent-stack}/bin/steward --root ${config.home.homeDirectory}/dev";
      Environment = [ "LORE_BIN=${pkgs.lore}/bin/lore" ];
      EnvironmentFile = config.sops.templates."steward.env".path;
      WorkingDirectory = config.home.homeDirectory;
      Restart = "on-failure";
      RestartSec = 5;
    };
    Install.WantedBy = [ "default.target" ];
  };

  # The digest reuses the steward's Telegram path; a separate timer running the
  # retro agent would add a model call and a second sender for the same message.
  systemd.user.services.steward-digest = {
    Unit.Description = "OpenCode steward read-only digest";
    Service = {
      Type = "oneshot";
      ExecStart = "${pkgs.agent-stack}/bin/steward --digest --root ${config.home.homeDirectory}/dev";
      EnvironmentFile = config.sops.templates."steward.env".path;
      WorkingDirectory = config.home.homeDirectory;
    };
  };

  systemd.user.timers.steward-digest = {
    Unit.Description = "Weekly OpenCode steward digest";
    Timer = {
      OnCalendar = "Mon *-*-* 08:00";
      Persistent = true;
    };
    Install.WantedBy = [ "timers.target" ];
  };
}
