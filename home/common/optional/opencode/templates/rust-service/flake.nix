{
  description = "{{project}}";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};
    in
    {
      devShells.${system}.default = pkgs.mkShell {
        packages = with pkgs; [
          cargo
          rustc
          rustfmt
          clippy
          cargo-nextest
          cargo-deny
          cargo-machete
          just
        ];
      };

      # The lock file is intentionally not committed. Generate it first:
      #   nix develop -c cargo generate-lockfile
      packages.${system}.default = pkgs.rustPlatform.buildRustPackage {
        pname = "{{project}}";
        version = "0.1.0";
        src = ./.;
        cargoLock.lockFile = ./Cargo.lock;
      };

      formatter.${system} = pkgs.nixfmt-rfc-style;
    };
}
