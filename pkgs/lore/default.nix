{
  lib,
  rustPlatform,
  makeWrapper,
  backlog-md,
  git,
  zsh,
}:
rustPlatform.buildRustPackage {
  pname = "lore";
  version = "0.1.0";
  # Local `target/` directories are large and must not be copied into the store.
  src = lib.cleanSourceWith {
    src = ./.;
    filter = path: _type: (baseNameOf path) != "target";
  };

  cargoLock.lockFile = ./Cargo.lock;
  doCheck = true;

  postCheck = ''
    zsh tests/completion.zsh
  '';

  nativeBuildInputs = [
    makeWrapper
    zsh
    # The test suite shells out to real `git`.
    git
  ];
  postInstall = ''
    install -Dm444 completions/_lore $out/share/zsh/site-functions/_lore
    "$out/bin/lore" completions zsh \
      | sed -e '1{/^#compdef/d}' -e 's/_lore/_lore_clap/g' \
      > $out/share/zsh/site-functions/_lore_clap
    grep -q '^_lore_clap()' $out/share/zsh/site-functions/_lore_clap
    if grep -q '^#compdef' $out/share/zsh/site-functions/_lore_clap; then
      echo "generated completion still has #compdef" >&2
      exit 1
    fi
    zsh -n completions/_lore
    zsh -n $out/share/zsh/site-functions/_lore_clap
    wrapProgram $out/bin/lore \
      --prefix PATH : ${
        lib.makeBinPath [
          backlog-md
          git
        ]
      }
  '';

  meta.mainProgram = "lore";
}
