{ pkgs, lib, ... }:
let
  # shortcut: Electron 43 matches Obsidian 1.15.1's bundled 43.8.9; the default
  # 45 throws "Cannot read properties of undefined (reading 'origin')" when a
  # vault opens. Drop when nixpkgs pins a compatible Electron.
  obsidian = pkgs.unstable.obsidian.override { electron = pkgs.unstable.electron_43; };

  # nixpkgs-unstable still ships 0.19.6; pin upstream 0.19.13.
  # Drop when pkgs.unstable.defuddle.version >= "0.19.13".
  defuddleSrc = pkgs.unstable.fetchFromGitHub {
    owner = "kepano";
    repo = "defuddle";
    tag = "0.19.13";
    hash = "sha256-8Y2EJdttRZQBsalUjmpWPxkq9JmRbShhsauD3j8x7/g=";
  };
  defuddle = pkgs.unstable.defuddle.overrideAttrs (old: {
    version = "0.19.13";
    src = defuddleSrc;
    npmDeps = pkgs.unstable.fetchNpmDeps {
      src = defuddleSrc;
      hash = "sha256-yHBpI9+RIjv5wB20JznNlrKFxLa5d8Bm8CqTuSTfv0Y=";
    };
  });

  defaultPlugins = [
    "vscode-editor"
    "obsidian-excalidraw-plugin"
  ];
in
{
  home.packages = [
    obsidian
    defuddle
    pkgs.knap
    pkgs.unstable.obsidian-headless
    (pkgs.writeShellScriptBin "obs" ''
      dir=$(${pkgs.lore}/bin/lore bundle 2>/dev/null) || dir="$HOME/lore"
      dir=$(cd "$dir" 2>/dev/null && pwd -P) || {
        printf 'obs: %s is not a directory\n' "$dir" >&2
        exit 1
      }
      # A repo's lore/ bundle opens the repo root, so src/ and lore/ share one vault.
      if [ "$(basename "$dir")" = lore ] && [ -e "$(dirname "$dir")/.git" ]; then
        dir=$(dirname "$dir")
      fi
      config="''${XDG_CONFIG_HOME:-$HOME/.config}/obsidian/obsidian.json"
      id=$(${pkgs.jq}/bin/jq -r --arg p "$dir" \
        '.vaults // {} | to_entries[] | select(.value.path == $p) | .key' \
        "$config" 2>/dev/null | head -n 1)
      if [ -n "$id" ]; then
        exec ${obsidian}/bin/obsidian "obsidian://open?vault=$id"
      fi
      printf 'obs: %s is not a registered Obsidian vault; use "Open folder as vault" once\n' "$dir" >&2
      exec ${obsidian}/bin/obsidian 'obsidian://choose-vault'
    '')
  ];

  # Default vault plugins; newproj copies these into new vaults.
  home.file = lib.listToAttrs (
    map (id: {
      name = ".local/share/obsidian/plugins/${id}";
      value.source = pkgs.obsidianPlugins.${id};
    }) defaultPlugins
  );
}
