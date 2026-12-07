{
  lib,
  rustPlatform,
  installShellFiles,
}:
rustPlatform.buildRustPackage {
  pname = "agent-stack";
  version = "0.1.0";
  # Local `target/` directories are large and must not be copied into the store.
  src = lib.cleanSourceWith {
    src = ./.;
    filter = path: _type: (baseNameOf path) != "target";
  };

  cargoHash = "sha256-g8BGyNDhap1j7TNWZanbNhfRC/0AFw0SwSpLUDnN/1g=";
  doCheck = true;

  nativeBuildInputs = [ installShellFiles ];

  meta.mainProgram = "agentctl";

  dontCargoInstall = true;
  installPhase = ''
    runHook preInstall
    mkdir -p $out/bin
    for bin in agentctl steward newproj; do
      install -Dm755 "$(find target -type f -path "*/release/$bin" -print -quit)" "$out/bin/$bin"
    done
    installShellCompletion --cmd agentctl --zsh <($out/bin/agentctl completions zsh)
    installShellCompletion --cmd steward --zsh <($out/bin/steward --completions zsh)
    installShellCompletion --cmd newproj --zsh <($out/bin/newproj completions zsh)
    runHook postInstall
  '';
}
