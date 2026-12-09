# Jade carries niri PR #3800 (virtual outputs) from a fork until it is merged
# upstream. See the lore decision in the nix-config bundle.
{ ... }:
{
  nixpkgs.overlays = [
    (final: prev: {
      unstable = prev.unstable // {
        niri = prev.unstable.niri.overrideAttrs (old: {
          version = "26.04+virt-48d5da2";
          src = final.fetchFromGitHub {
            owner = "willybarret";
            repo = "niri";
            rev = "48d5da26e426fc5068bcaba15e8167cdf5407b46";
            hash = "sha256-y5TnRYHbytzdE7n1DzGqxa+R0jLTTqkVD+e4OugEopU=";
          };
          cargoHash = "sha256-tf7VucM7daPMynNs/mRcAAQr2Cx55NOkOUcvtLwmq1w=";
          # The fork source does not report the synthetic version above.
          doInstallCheck = false;
        });
      };
    })
  ];
}
