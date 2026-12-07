{ inputs, pkgs, ... }:
let
  # The graphify skill embeds a uv/pip installer and hardcodes `python3` as its
  # fallback interpreter. nixpkgs does not expose python3Packages.graphify, so
  # build an interpreter that has the module and point the skill at it.
  # `toPythonModule` is required: `withPackages` silently drops derivations
  # without a matching `pythonModule` passthru, and the top-level package has
  # none.
  graphifyPy = pkgs.unstable.python3.withPackages (_: [
    (pkgs.unstable.python3.pkgs.toPythonModule pkgs.unstable.graphify)
  ]);

  graphifySkill = pkgs.runCommand "graphify-skill" { } ''
    mkdir -p $out/references
    cp ${pkgs.unstable.graphify.src}/graphify/skill-opencode.md $out/SKILL.md
    cp ${pkgs.unstable.graphify.src}/graphify/skills/opencode/references/*.md $out/references/
    chmod u+w $out/SKILL.md
    substituteInPlace $out/SKILL.md \
      --replace-fail 'PYTHON=""' 'PYTHON="${graphifyPy}/bin/python3"' \
      --replace-fail 'PYTHON="python3"' 'PYTHON="${graphifyPy}/bin/python3"'
  '';

  # One directory, one symlink. Nested home.file entries would also work, but
  # would scatter the tree across several places to update.
  skills = pkgs.runCommand "agents-skills" { } ''
    mkdir -p $out
    cp -r ${./skills}/. $out/
    cp -r ${inputs.nix-secrets.outPath}/skills/. $out/
    cp -r ${graphifySkill} $out/graphify
    # Only the harness-neutral skill. The package's sibling wt-switch-create
    # calls Claude Code's EnterWorktree tool, which OpenCode does not have.
    cp -r ${pkgs.unstable.worktrunk}/share/skills/worktrunk/worktrunk $out/worktrunk
    cp -r ${inputs.obsidian-skills}/plugins/obsidian/skills/. $out/
    install -Dm444 ${inputs.obsidian-skills}/plugins/obsidian/LICENSE $out/OBSIDIAN-SKILLS-LICENSE
    substituteInPlace $out/defuddle/SKILL.md --replace-fail \
      'If it is missing, explain the dependency and offer installation with `npm install -g defuddle`.' \
      'If it is missing, report that it is not installed; do not install it.'
    substituteInPlace $out/knap/SKILL.md --replace-fail \
      'If it is missing, explain that Knap requires Node.js 20 or later and offer installation with `npm install -g knap` or execution with `npx knap`.' \
      'If it is missing, report that it is not installed; do not install it.'
    substituteInPlace $out/obsidian-headless/SKILL.md --replace-fail \
      'If it is missing, explain that Obsidian Headless requires Node.js 22 or later and offer installation with `npm install -g obsidian-headless`.' \
      'If it is missing, report that it is not installed; do not install it.'
  '';
in
{
  home.file.".agents/AGENTS.md".source = ./AGENTS.md;
  home.file.".agents/skills".source = skills;
}
