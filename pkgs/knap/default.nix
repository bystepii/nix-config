{
  lib,
  stdenv,
  fetchurl,
  makeWrapper,
  nodejs_22,
}:
stdenv.mkDerivation (finalAttrs: {
  pname = "knap";
  version = "0.6.0";
  src = fetchurl {
    url = "https://registry.npmjs.org/knap/-/knap-${finalAttrs.version}.tgz";
    hash = "sha256-5AUryJfbJNTxpE9ZzYJHVRqRSGcimpuhqWk59LAkQuQ=";
  };
  # The npm tarball imports dayjs at runtime; it is not bundled.
  dayjs = fetchurl {
    url = "https://registry.npmjs.org/dayjs/-/dayjs-1.11.23.tgz";
    hash = "sha256-faD/Vd221AULkeoKEajp2SwEgwUVUDk4c3PyC+CA5ZQ=";
  };
  nativeBuildInputs = [ makeWrapper ];
  installPhase = ''
    runHook preInstall
    mkdir -p $out/lib/knap $out/bin
    cp -r . $out/lib/knap
    mkdir -p $out/lib/knap/node_modules/dayjs
    tar -xzf ${finalAttrs.dayjs} --strip-components=1 \
      -C $out/lib/knap/node_modules/dayjs
    makeWrapper ${nodejs_22}/bin/node $out/bin/knap \
      --add-flags $out/lib/knap/dist/cli.js
    runHook postInstall
  '';
  meta = {
    description = "Template engine for creating Markdown";
    homepage = "https://github.com/obsidianmd/knap";
    license = lib.licenses.mit;
    mainProgram = "knap";
    platforms = lib.platforms.all;
  };
})
