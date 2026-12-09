{
  config,
  inputs,
  lib,
  pkgs,
  ...
}:
{
  imports = lib.flatten [
    #
    # ========== Hardware ==========
    #
    inputs.nixos-facter-modules.nixosModules.facter
    { config.facter.reportPath = ./facter.json; }

    (import "${inputs.nixos-hardware}/common/cpu/intel/default.nix")
    (import "${inputs.nixos-hardware}/common/cpu/intel/coffee-lake/default.nix")
    (import "${inputs.nixos-hardware}/common/gpu/nvidia/pascal/default.nix")
    (import "${inputs.nixos-hardware}/common/pc/laptop/default.nix")
    (import "${inputs.nixos-hardware}/common/pc/ssd/default.nix")
    (import "${inputs.nixos-hardware}/common/pc/laptop/hdd/default.nix")

    # Secure Boot via lanzaboote
    inputs.lanzaboote.nixosModules.lanzaboote

    #
    # ========== Modules ==========
    #
    (lib.custom.scanPaths ./.)

    (map lib.custom.relativeToRoot (
      # ========== Required modules==========
      [
        "hosts/common/core"
      ]
      # ========== Optional common modules ==========
      ++ (map (f: "hosts/common/optional/${f}") [
        # Services
        "services/openssh.nix" # allow remote SSH access
        "yubikey.nix" # yubikey related packages and configs
        "luks-fido2.nix" # unlock LUKS with FIDO2 token (YubiKey)

        # VPN
        "wireguard-client.nix"

        # Desktop
        "fonts.nix"

        # NFS mounts
        # "nfs-laptop-mounts.nix"

        # GPU / Gaming
        "nvidia.nix"
        "gaming-nvidia.nix"

        # Containerization
        "docker.nix"

        # Desktop tools
        "polkit-agent.nix" # graphical polkit authentication agent
      ])
      ++ [ "modules/hosts/nixos/wifi.nix" ]
    ))
  ];

  # GPG agent - makes YubiKey OpenPGP keys available via ssh-agent
  # TODO: maybe move this to some module
  programs.gnupg.agent.enable = true;
  programs.gnupg.agent.enableSSHSupport = true;
  programs.gnupg.agent.enableExtraSocket = true;

  # Enable FIDO2 unlock for the primary LUKS volume using YubiKey (PIN required)
  luksFido2.enable = true;

  # Enable boltclt
  services.hardware.bolt.enable = true;

  # Sunshine game streaming to the TV over Moonlight (LAN only)
  networking.firewall.allowedTCPPorts = [
    47984
    47989
    47990
    48010
  ];
  networking.firewall.allowedUDPPorts = [
    47998
    47999
    48000
    48002
    48010
  ];

  # Avahi mDNS so Moonlight auto-discovers Sunshine (_nvstream._tcp).
  # NixOS disables publishing by default, which makes every service
  # registration fail with "Not permitted".
  services.avahi = {
    enable = true;
    openFirewall = true;
    publish = {
      enable = true;
      userServices = true;
    };
  };

  introdus.niri.enable = true;
  introdus.services.silent-sddm.enable = true;
  introdus.services.silent-sddm.theme = "default";
  services.displayManager.sddm.wayland.enable = lib.mkForce true;
  introdus.services.audio.enable = true;

  wifi = {
    enable = true;
    roaming = true;
    wlans = [ "eduroam" ];
  };

  # Battery services for noctalia
  batteryPowerServices.enable = true;

  # Required for graphical session
  hardware.graphics.enable = true;

  # GTX 1060 (Pascal) dropped in 595; 580 LTSB branch supports it and builds on kernel 7.x
  hardware.nvidia.package = lib.mkForce config.boot.kernelPackages.nvidiaPackages.legacy_580;

  # Set early framebuffer resolution for all monitors
  boot.kernelParams = lib.map (
    m: "video=${m.name}:${lib.toString m.width}x${lib.toString m.height}@${lib.toString m.refreshRate}"
  ) config.monitors;

  # Secure Boot with lanzaboote (replaces systemd-boot)
  boot.loader.systemd-boot.enable = lib.mkForce false;
  boot.lanzaboote = {
    enable = true;
    pkiBundle = "/var/lib/sbctl";

    # Automatic Secure Boot key generation and enrollment
    autoGenerateKeys.enable = true;
    autoEnrollKeys = {
      enable = true;
      # Include Microsoft keys for Windows/Ubuntu dual-boot compatibility
      includeMicrosoftKeys = true;
      # Automatically reboot after enrollment preparation
      autoReboot = true;
    };
  };

  environment.systemPackages = [ pkgs.sbctl ];

  environment.persistence."${config.hostSpec.persistFolder}".directories = [
    "/var/lib/sbctl" # Secure Boot keys (required with impermanence)
    "/var/lib/boltd" # Thunderbolt device authorization database
  ];

  boot.loader.efi.canTouchEfiVariables = true;
  boot.loader.timeout = 5;

  boot.initrd = {
    systemd.enable = true;
    kernelModules = [
      "xhci_pci"
      "ohci_pci"
      "ehci_pci"
      "ahci"
      "usbhid"
      "sr_mod"
    ];
    # luks.forceLuksSupportInInitrd = true;
  };

  # Remote Nix builders via ProxyJump
  services.remoteBuilder.enable = true;

  # boot.kernelParams = [
  #   "systemd.setenv=SYSTEMD_SULOGIN_FORCE=1"
  # ];

  # fileSystems."/boot".options = [ "umask=0077" ];

  # environment.systemPackages = lib.attrValues {
  #   inherit (pkgs)
  #     wget
  #     curl
  #     rsync
  #     git
  #     ;
  # };
}
