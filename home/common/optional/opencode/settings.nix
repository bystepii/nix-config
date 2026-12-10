{ config, lib, ... }:
let
  rule = action: resource: effect: { inherit action resource effect; };
  home = config.home.homeDirectory;

  # The read-only shell families are fenced from secret paths exactly like
  # rg/cat. `awk` is left out because every `awk` call is denied outright.
  secretReaders = [
    "grep"
    "head"
    "tail"
    "find"
    "sed"
    "jq"
    "sort"
    "uniq"
    "cut"
    "tr"
  ];
  secretPaths = [
    "*.env*"
    "*secrets*"
    "*/.ssh/*"
    "*.key"
    # The OpenCode service descriptor carries the server password.
    "*service*.json"
    "*/.local/share/opencode/auth.json"
  ];
  secretReads = lib.concatMap (c: map (p: "${c} ${p}") secretPaths) secretReaders;
  # `git add`/`diff`/`show`/`log` must never touch or print a secret file;
  # the bare `*auth.json` covers every auth store, not just OpenCode's.
  gitSecretPaths = secretPaths ++ [ "*auth.json" ];

  # Policy-layer fences. Policies are the last layer and never prompt, so an
  # agent-level `read "*"`/`edit "*"` allow cannot widen them.
  protectedPaths = secretPaths ++ [
    "*/.config/opencode/*"
    "*/.local/share/opencode/*"
    "*/.local/state/opencode/*"
  ];
  secretPolicies =
    map (r: rule "tool.use" "read:${r}" "deny") secretPaths
    ++ map (r: rule "tool.use" "shell:*>*${r}" "deny") protectedPaths;

  # SSRF: every loopback, link-local, and RFC1918 target, http or https.
  privateFetch =
    let
      hosts = [
        "127.0.0.1*"
        "localhost*"
        "0.0.0.0*"
        "10.*"
        "192.168.*"
        "169.254.*"
        "[::1]*"
      ]
      ++ map (n: "172.${toString n}.*") (lib.range 16 31);
    in
    lib.concatMap (scheme: map (host: "${scheme}://${host}") hosts) [
      "http"
      "https"
    ];

  # `git push` stays denied in every wrapper and `-C` form. `add`/`commit` are
  # not here: they are only allowed at the `commit` agent's ask (D048).
  gitWritePolicies = lib.concatMap (v: [
    (rule "tool.use" "shell:git ${v} *" "deny")
    (rule "tool.use" "shell:git -C * ${v} *" "deny")
    (rule "tool.use" "shell:nix develop -c git ${v} *" "deny")
    (rule "tool.use" "shell:nix develop -c git -C * ${v} *" "deny")
    (rule "tool.use" "shell:sh -c *git ${v} *" "deny")
    (rule "tool.use" "shell:sh -c *git -C * ${v} *" "deny")
    (rule "tool.use" "shell:bash -c *git ${v} *" "deny")
    (rule "tool.use" "shell:bash -c *git -C * ${v} *" "deny")
    (rule "tool.use" "shell:env *git ${v} *" "deny")
    (rule "tool.use" "shell:env *git -C * ${v} *" "deny")
  ]) [ "push" ];
in
{
  default_agent = "build";

  plugins = [
    "@dietrichgebert/ponytail@5.3.3"
    ./plugins/retro-log
    ./plugins/agent-reminders
  ];

  references.nix = {
    path = "${home}/dev/nix/nix-config";
    description = "NixOS and Home Manager configuration for this machine; consult for module, host, package, and formatting conventions.";
  };

  # Ordered rules: broad default first, narrow allowances next, hard denials
  # last. The last matching rule wins.
  #
  # Deliberately no broad `nix develop *` or `cargo *` allowance: those would
  # match `nix develop -c git push` and `cargo run`, overriding the denials.
  permissions = [
    (rule "shell" "*" "ask")

    # External path boundary: deny by default. Only OpenCode's own config and
    # data trees (read-only), this repo, and scratch space are allowed.
    # Everything else, including ~/.ssh and ~/dev/nix/nix-secrets, is out of
    # bounds.
    (rule "external_directory" "*" "deny")
    (rule "external_directory" "${home}/.config/opencode" "allow")
    (rule "external_directory" "${home}/.config/opencode/*" "allow")
    (rule "external_directory" "${home}/.local/share/opencode" "allow")
    (rule "external_directory" "${home}/.local/share/opencode/*" "allow")
    (rule "external_directory" "${home}/.local/state/opencode" "allow")
    (rule "external_directory" "${home}/.local/state/opencode/*" "allow")
    (rule "external_directory" "${home}/dev/nix/nix-config" "allow")
    (rule "external_directory" "${home}/dev/nix/nix-config/*" "allow")
    (rule "external_directory" "${home}/lore" "allow")
    (rule "external_directory" "${home}/lore/*" "allow")
    (rule "external_directory" "/tmp/opencode" "allow")
    (rule "external_directory" "/tmp/opencode/*" "allow")

    # Read-only inspection. No `cat`/`head`/`tail`: use the read tool, which
    # already asks for `*.env`. `rg` is needed for code search and is fenced
    # away from secret paths below.
    (rule "shell" "git status *" "allow")
    (rule "shell" "git diff *" "allow")
    (rule "shell" "git log *" "allow")
    (rule "shell" "git show *" "allow")
    (rule "shell" "rg *" "allow")
    (rule "shell" "ls *" "allow")
    (rule "shell" "wc *" "allow")

    # Compound shell: the navigation and inspection prefixes that carry most
    # real calls, plus the read-only cluster/Pi profiles. Raw `kubectl` and
    # `ssh` keep the default ask; write agents still approve them per call.
    (rule "shell" "cd *" "allow")
    (rule "shell" "echo *" "allow")
    (rule "shell" "printf *" "allow")
    (rule "shell" "pwd*" "allow")
    (rule "shell" "command -v *" "allow")
    (rule "shell" "which *" "allow")
    (rule "shell" "type *" "allow")
    (rule "shell" "test *" "allow")
    (rule "shell" "true *" "allow")
    (rule "shell" "false *" "allow")
    (rule "shell" "stat *" "allow")
    (rule "shell" "file *" "allow")
    (rule "shell" "date *" "allow")
    (rule "shell" "kubectl-ro *" "allow")
    (rule "shell" "pi-ro *" "allow")

    # Project entry points. The recipe names are fixed; everything else in the
    # justfile stays at ask.
    (rule "shell" "just check*" "allow")
    (rule "shell" "just test*" "allow")
    (rule "shell" "just lint*" "allow")
    (rule "shell" "just fmt*" "allow")

    # Repo scripts and just recipes are reviewed through edit/write, so running
    # one is approval-free. Residual risk: a reviewed script can still run any
    # command the global policy allows, and a just recipe can chain one.
    (rule "shell" "bash scripts/*" "allow")
    (rule "shell" "sh scripts/*" "allow")

    # Help and version output only.
    (rule "shell" "defuddle --help*" "allow")
    (rule "shell" "defuddle --version*" "allow")
    (rule "shell" "knap --help*" "allow")
    (rule "shell" "knap --version*" "allow")
    (rule "shell" "ob --help*" "allow")
    (rule "shell" "ob --version*" "allow")
    (rule "shell" "obsidian --help*" "allow")
    (rule "shell" "obsidian help*" "allow")

    # Native research tools. No shell `curl`. External URLs are allowed, but
    # loopback/private ranges and file:// are SSRF, not research.
    (rule "webfetch" "*" "allow")
    (rule "webfetch" "file://*" "deny")
    (rule "websearch" "*" "allow")

    # Worktrees and the code graph. `wt switch -x <cmd>` executes an arbitrary
    # command, so switching stays at the default ask and never gets an allow:
    # that would launder `git push` past the denials below. `wt merge` rewrites
    # the default branch, so it is denied outright.
    (rule "shell" "wt list*" "allow")
    (rule "shell" "wt merge*" "deny")

    # graphify: only the pipeline's local read, rebuild, and export steps.
    # Everything else prompts; the installers are denied because they write
    # into HM-owned trees, install git hooks, or run pip.
    (rule "shell" "graphify query*" "allow")
    (rule "shell" "graphify path*" "allow")
    (rule "shell" "graphify explain*" "allow")
    (rule "shell" "graphify update*" "allow")
    (rule "shell" "graphify --update*" "allow")
    (rule "shell" "graphify --cluster-only*" "allow")
    (rule "shell" "graphify export html*" "allow")
    (rule "shell" "graphify export obsidian*" "allow")
    (rule "shell" "graphify --help*" "allow")
    (rule "shell" "graphify -h*" "allow")
    (rule "shell" "graphify install*" "deny")
    (rule "shell" "graphify uninstall*" "deny")
    (rule "shell" "graphify upgrade*" "deny")
    (rule "shell" "graphify hook*" "deny")
    (rule "shell" "graphify export*" "deny")

    # Notes and tasks. Read-only subcommands are allowed; every mutating one
    # (including `index` and `recall`, which write generated Markdown) falls
    # back to ask.
    # `capture` (appends one line to inbox.md) and `note` (writes one file and
    # only opens $EDITOR when stdin and stdout are TTYs) are safe, so they stay
    # allowed.
    (rule "shell" "lore *" "allow")
    (rule "shell" "lore init*" "ask")
    # One approval of `newproj adopt` runs both `lore new` and `lore move`;
    # these asks do not fire for its child processes, so `newproj adopt` must
    # stay at the default ask (no allow rule).
    (rule "shell" "lore new*" "ask")
    (rule "shell" "lore link*" "ask")
    (rule "shell" "lore unlink*" "ask")
    (rule "shell" "lore move*" "ask")
    (rule "shell" "lore index*" "ask")
    (rule "shell" "lore recall*" "ask")
    (rule "shell" "lore backlog *" "ask")
    (rule "shell" "lore backlog instructions*" "allow")
    (rule "shell" "lore backlog doc view*" "allow")
    (rule "shell" "lore backlog decision view*" "allow")
    (rule "shell" "lore backlog task list*" "allow")
    (rule "shell" "lore backlog task view*" "allow")
    (rule "shell" "lore backlog board*" "allow")
    (rule "shell" "lore backlog search*" "allow")
    (rule "shell" "lore backlog doc list*" "allow")
    (rule "shell" "lore backlog decision list*" "allow")
    (rule "shell" "lore backlog -h*" "allow")
    (rule "shell" "lore backlog --help*" "allow")
    (rule "shell" "lore backlog -v*" "allow")
    (rule "shell" "lore backlog --version*" "allow")
    (rule "shell" "backlog task list*" "allow")
    (rule "shell" "backlog task view*" "allow")
    (rule "shell" "backlog board*" "allow")
    (rule "shell" "backlog search*" "allow")
    (rule "shell" "backlog instructions*" "allow")
    (rule "shell" "backlog decision list*" "allow")
    (rule "shell" "backlog decision view*" "allow")
    (rule "shell" "backlog doc list*" "allow")
    (rule "shell" "backlog doc view*" "allow")

    # Redact can rewrite files; only the read-only check is approval-free.
    (rule "shell" "lore redact*" "ask")
    (rule "shell" "lore redact --check*" "allow")

    # Evaluation and building. Never activation. `nix eval` runs arbitrary Nix,
    # and the readFile/getEnv policies miss quoted attribute access,
    # so it stays at the default ask rather than a global allow.
    (rule "shell" "nix flake check*" "allow")
    (rule "shell" "nix flake show*" "allow")
    (rule "shell" "nix flake metadata*" "allow")
    (rule "shell" "nix build *" "allow")

    # Devshell-wrapped, safe inner commands only.
    (rule "shell" "nix develop -c cargo build*" "allow")
    (rule "shell" "nix develop -c cargo test*" "allow")
    (rule "shell" "nix develop -c cargo clippy*" "allow")
    (rule "shell" "nix develop -c cargo fmt*" "allow")
    (rule "shell" "nix develop -c cargo nextest*" "allow")
    (rule "shell" "nix develop -c cargo check*" "allow")
    (rule "shell" "nix develop -c cargo deny*" "allow")
    (rule "shell" "nix develop -c cargo machete*" "allow")
    (rule "shell" "nix develop -c just check*" "allow")
    (rule "shell" "nix develop -c just test*" "allow")
    (rule "shell" "nix develop -c just fmt*" "allow")
    (rule "shell" "nix develop -c just lint*" "allow")
    (rule "shell" "nix develop -c nixfmt*" "allow")

    # Plain cargo, safe subcommands only.
    (rule "shell" "cargo build*" "allow")
    (rule "shell" "cargo test*" "allow")
    (rule "shell" "cargo clippy*" "allow")
    (rule "shell" "cargo fmt*" "allow")
    (rule "shell" "cargo nextest*" "allow")
    (rule "shell" "cargo check*" "allow")
    (rule "shell" "cargo deny*" "allow")
    (rule "shell" "cargo machete*" "allow")

    # Secret paths via shell. `rg` is the only broad reader we allow.
    (rule "shell" "rg *.env*" "deny")
    (rule "shell" "rg */.ssh/*" "deny")
    (rule "shell" "rg *secrets*" "deny")
    (rule "shell" "rg *service*.json" "deny")
    (rule "shell" "cat *.env*" "deny")
    (rule "shell" "cat */.ssh/*" "deny")
    (rule "shell" "cat *secrets*" "deny")
    (rule "shell" "cat *service*.json" "deny")
    (rule "shell" "head *.env*" "deny")
    (rule "shell" "tail *.env*" "deny")

    # `find -exec` and `awk` turn a read-only family into arbitrary code.
    (rule "shell" "find *-exec*" "deny")
    (rule "shell" "awk *" "deny")

    # Hard denials. Keep after every allow.
    (rule "shell" "git push*" "deny")
    # add/commit stay `ask`, not deny: the global deny resolves before the
    # `commit` agent's ask, so `/commit` could never run (D048). Every other
    # agent keeps its own agent-level deny; only `commit` can reach these.
    (rule "shell" "git commit*" "ask")
    (rule "shell" "git add*" "ask")
    (rule "shell" "git -C * add*" "ask")
    (rule "shell" "git -C * commit*" "ask")
    (rule "shell" "git -C * push*" "deny")
    (rule "shell" "git reset --hard*" "deny")
    (rule "shell" "git clean -fd*" "deny")
    (rule "shell" "git restore*" "deny")
    (rule "shell" "git checkout -- *" "deny")
    (rule "shell" "git rebase*" "deny")
    (rule "shell" "git filter-branch*" "deny")
    (rule "shell" "git -C * reset --hard*" "deny")
    (rule "shell" "git -C * clean -fd*" "deny")
    (rule "shell" "git -C * restore*" "deny")
    (rule "shell" "git -C * checkout -- *" "deny")
    (rule "shell" "git -C * rebase*" "deny")
    (rule "shell" "git -C * filter-branch*" "deny")
    (rule "shell" "kubectl delete namespace*" "deny")
    (rule "shell" "kubectl delete pv*" "deny")
    (rule "shell" "kubectl delete * --all*" "deny")
    (rule "shell" "kubectl delete * -A*" "deny")
    (rule "shell" "kubectl delete * --all-namespaces*" "deny")
    (rule "shell" "ssh * rm -rf /*" "deny")
    (rule "shell" "ssh * rm -rf ~*" "deny")
    (rule "shell" "sudo *" "deny")
    (rule "shell" "apt*" "deny")
    (rule "shell" "apt-get*" "deny")
    (rule "shell" "dnf*" "deny")
    (rule "shell" "pacman*" "deny")
    (rule "shell" "cargo install*" "deny")
    (rule "shell" "nix profile *" "deny")
    (rule "shell" "nix-env *" "deny")
    (rule "shell" "nixos-rebuild *" "deny")
    (rule "shell" "home-manager *" "deny")
    (rule "shell" "systemctl *" "deny")
    (rule "shell" "rm -rf /*" "deny")

    (rule "edit" "*.env" "deny")
    (rule "edit" "*.env.*" "deny")
    (rule "edit" "*secrets*" "deny")
    (rule "edit" "*.key" "deny")
    (rule "edit" "${home}/.config/opencode/*" "deny")
    (rule "edit" "${home}/.local/share/opencode/*" "deny")
    (rule "edit" "${home}/.local/state/opencode/*" "deny")

    # Credential files inside the allowed config/data trees.
    (rule "read" "${home}/.config/opencode/service*.json" "deny")
    (rule "read" "${home}/.local/share/opencode/auth.json" "deny")
  ]
  # Internal targets are SSRF, not research; appended after the allow so they win.
  ++ map (r: rule "webfetch" r "deny") privateFetch
  # Same secret-path fence for the read-only shell families.
  ++ map (r: rule "shell" r "deny") secretReads;

  # Policies are binary and never prompt. They run after permissions, so they
  # also close any accidental widening from an agent-level rule.
  policies = [
    (rule "tool.use" "shell:git push *" "deny")

    # Recipes that run `git add`/`git commit` themselves (justfile:17, 143,
    # 220-221, 244) and the recipes that chain into them, so the add/commit
    # deny cannot be reached through `just`. The `just * dev*` form tolerates
    # `just --justfile <file> <recipe>`, `just -f x <recipe>`, and `just -- <recipe>`;
    # `dev` is matched at the start of a word only, so a `/dev/` path segment
    # does not trip it.
    (rule "tool.use" "shell:just *pin*" "deny")
    (rule "tool.use" "shell:just *rekey*" "deny")
    (rule "tool.use" "shell:just *rebuild*" "deny")
    (rule "tool.use" "shell:just *upgrade*" "deny")
    (rule "tool.use" "shell:just dev*" "deny")
    (rule "tool.use" "shell:just * dev*" "deny")
    (rule "tool.use" "shell:just *facter*" "deny")

    (rule "tool.use" "shell:sudo *" "deny")
    (rule "tool.use" "shell:nixos-rebuild *" "deny")
    (rule "tool.use" "shell:home-manager *" "deny")
    (rule "tool.use" "shell:cargo install *" "deny")
    (rule "tool.use" "shell:nix profile *" "deny")
    (rule "tool.use" "shell:nix develop -c git push *" "deny")
    (rule "tool.use" "shell:nix develop -c sudo *" "deny")
    (rule "tool.use" "shell:nix develop -c nixos-rebuild *" "deny")
    (rule "tool.use" "shell:nix develop -c home-manager *" "deny")
    (rule "tool.use" "shell:nix develop -c cargo install *" "deny")
    (rule "tool.use" "shell:sh -c git push *" "deny")
    (rule "tool.use" "shell:bash -c git push *" "deny")
    (rule "tool.use" "shell:sh -c 'git push *" "deny")
    (rule "tool.use" "shell:sh -c \"git push *" "deny")
    (rule "tool.use" "shell:bash -c 'git push *" "deny")
    (rule "tool.use" "shell:bash -c \"git push *" "deny")
    (rule "tool.use" "shell:cat *.env*" "deny")
    (rule "tool.use" "shell:rg *.env*" "deny")
    (rule "tool.use" "shell:rg */.ssh/*" "deny")
    (rule "tool.use" "shell:rg *secrets*" "deny")
    (rule "tool.use" "edit:*.env" "deny")
    (rule "tool.use" "edit:*.env.*" "deny")
    (rule "tool.use" "edit:*secrets*" "deny")
    (rule "tool.use" "edit:*.key" "deny")
    (rule "tool.use" "edit:${home}/.ssh/*" "deny")
    (rule "tool.use" "edit:${home}/.gnupg/*" "deny")
    (rule "tool.use" "edit:${home}/.config/sops/*" "deny")
    (rule "tool.use" "edit:${home}/dev/nix/nix-secrets/*" "deny")
    (rule "tool.use" "edit:${home}/.config/opencode/*" "deny")
    (rule "tool.use" "edit:${home}/.local/share/opencode/*" "deny")
    (rule "tool.use" "edit:${home}/.local/state/opencode/*" "deny")

    # `nix eval` asks (arbitrary Nix); if approved, it is still not a file/env
    # reader. The policies cover the plain spellings only.
    (rule "tool.use" "shell:nix eval *readFile*" "deny")
    (rule "tool.use" "shell:nix eval *getEnv*" "deny")

    # Destructive git forms, including the -C repo override.
    (rule "tool.use" "shell:git reset --hard*" "deny")
    (rule "tool.use" "shell:git clean -fd*" "deny")
    (rule "tool.use" "shell:git restore*" "deny")
    (rule "tool.use" "shell:git checkout -- *" "deny")
    (rule "tool.use" "shell:git rebase*" "deny")
    (rule "tool.use" "shell:git filter-branch*" "deny")
    (rule "tool.use" "shell:git -C * reset --hard*" "deny")
    (rule "tool.use" "shell:git -C * clean -fd*" "deny")
    (rule "tool.use" "shell:git -C * restore*" "deny")
    (rule "tool.use" "shell:git -C * checkout -- *" "deny")
    (rule "tool.use" "shell:git -C * rebase*" "deny")
    (rule "tool.use" "shell:git -C * filter-branch*" "deny")

    # Destructive cluster forms; raw kubectl/ssh stay at ask.
    (rule "tool.use" "shell:kubectl delete namespace*" "deny")
    (rule "tool.use" "shell:kubectl delete pv*" "deny")
    (rule "tool.use" "shell:kubectl delete * --all*" "deny")
    (rule "tool.use" "shell:kubectl delete * -A*" "deny")
    (rule "tool.use" "shell:kubectl delete * --all-namespaces*" "deny")
    (rule "tool.use" "shell:ssh * rm -rf /*" "deny")
    (rule "tool.use" "shell:ssh * rm -rf ~*" "deny")

    # Local/loopback fetch targets are SSRF, not research.
    (rule "tool.use" "webfetch:http://127.0.0.1*" "deny")
    (rule "tool.use" "webfetch:http://localhost*" "deny")
    (rule "tool.use" "webfetch:file://*" "deny")
    (rule "tool.use" "webfetch:http://192.168.*" "deny")
    (rule "tool.use" "webfetch:http://10.*" "deny")
    (rule "tool.use" "webfetch:http://172.16.*" "deny")
  ]
  ++ gitWritePolicies
  ++ lib.concatMap (c: map (p: rule "tool.use" "shell:${c} ${p}" "deny") gitSecretPaths) (
    lib.concatMap
      (op: [
        "git ${op}"
        "git -C * ${op}"
      ])
      [
        "add"
        "diff"
        "show"
        "log"
      ]
  )
  ++ map (r: rule "tool.use" "shell:${r}" "deny") secretReads
  ++ secretPolicies
  ++ [
    # `find -exec` and `awk` are arbitrary code, not reads.
    (rule "tool.use" "shell:find *-exec*" "deny")
    (rule "tool.use" "shell:awk *" "deny")
    # `find` and `sort` write despite looking read-only; `rg --pre` executes.
    (rule "tool.use" "shell:find *-delete*" "deny")
    (rule "tool.use" "shell:find *-fprint*" "deny")
    (rule "tool.use" "shell:find *-ok*" "deny")
    (rule "tool.use" "shell:sort *-o*" "deny")
    (rule "tool.use" "shell:rg *--pre *" "deny")
    (rule "tool.use" "shell:rg *--pre=*" "deny")
    (rule "tool.use" "shell:rg *.key" "deny")
    (rule "tool.use" "shell:cat *.key" "deny")
    (rule "tool.use" "shell:rg *service*.json" "deny")
    (rule "tool.use" "shell:cat *service*.json" "deny")
  ];

  compaction = {
    auto = true;
    keep.tokens = 24000;
    buffer = "20%";
  };

  agents.compaction.model = "opencode-go/deepseek-v4.1-flash";
}
