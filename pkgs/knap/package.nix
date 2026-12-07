# nixpkgs' `lib.packagesFromDirectoryRecursive` only treats `<dir>/package.nix`
# as the entry point for a package directory; the definition lives in
# `default.nix` as specified.
import ./default.nix
