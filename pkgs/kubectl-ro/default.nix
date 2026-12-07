{ pkgs }:
pkgs.writeShellApplication {
  name = "kubectl-ro";
  runtimeInputs = [ pkgs.kubectl ];

  text = ''
    usage() {
      cat <<'EOF'
    kubectl-ro - read-only kubectl wrapper

    Allowed verbs:
      get  describe  logs  top  events  version  api-resources  explain  cluster-info

    The wrapper pins KUBECONFIG to ~/.kube/config, so the existing context and
    credentials are always the ones in use. Mutating or context-changing verbs
    are rejected: apply, create, delete, patch, edit, replace, scale, rollout,
    exec, port-forward, cordon, uncordon, drain, taint, label, annotate, set,
    cp, auth, proxy, config.

    Refused after the verb, including flag=value forms:
      --kubeconfig --context --server/-s --cluster --token --user/--username
      --password --as --as-uid --as-group --certificate-authority
      --client-certificate --client-key --tls-server-name
      --insecure-skip-tls-verify --raw

    Short flags are checked the way pflag bundles them: -AfFILE is -A plus
    -f FILE, and -AsURL is -A plus -s URL. Any single-dash group containing
    "s" is refused for every verb, and for get and describe any group
    containing "f" or "k" is refused as file or kustomize selection. So
    -fFILE, -kDIR, -f FILE, -AfFILE, -AkDIR, and -AsURL are all rejected.
    "logs -f" is still allowed because there -f means follow; "logs -sURL"
    is still refused. The bare "--" separator is allowed, and dash arguments
    after it follow the same short-arg rule.

    Secrets and ConfigMaps cannot be read: get and describe reject secret,
    secrets, configmap, configmaps, and cm, including type/name and *:type
    forms. File and kustomize selection (-f/--filename, -k/--kustomize) is
    refused for get and describe in separate, =value, attached, and bundled
    short forms, so a manifest cannot select them either.

    Kept: -n/--namespace, -o/--output, -l/--selector, --field-selector,
    --request-timeout, and the other read-only display flags.

    Usage: kubectl-ro <verb> [kubectl arguments...]
    EOF
    }

    refuse_flag() {
      printf 'kubectl-ro: refusing "%s": context, credential, and TLS overrides are not allowed\n' "$1" >&2
      printf 'kubectl-ro: the wrapper pins KUBECONFIG=%s\n' "$KUBECONFIG" >&2
      printf 'kubectl-ro: run "kubectl-ro --help" for the allowlist\n' >&2
      exit 1
    }

    refuse_resource() {
      printf 'kubectl-ro: refusing to read "%s": Secrets and ConfigMaps are not exposed by this wrapper\n' "$1" >&2
      printf 'kubectl-ro: ask a human if you need their contents\n' >&2
      exit 1
    }

    refuse_selection() {
      printf 'kubectl-ro: refusing "%s": file and kustomize selection are not allowed for get/describe\n' "$1" >&2
      printf 'kubectl-ro: name the resource instead so Secret and ConfigMap reads stay blocked\n' >&2
      exit 1
    }

    # True when the token names a Secret or ConfigMap resource. Handles comma
    # lists, type/name, *:type, and type.group forms.
    forbidden_resource() {
      local rest="$1" part token
      while [ -n "$rest" ]; do
        part="''${rest%%,*}"
        token="''${part%%/*}"
        token="''${token##*:}"
        token="''${token%%.*}"
        token="''${token,,}"
        case "$token" in
          secret | secrets | configmap | configmaps | cm)
            return 0
            ;;
        esac
        if [ "$part" = "$rest" ]; then
          break
        fi
        rest="''${rest#*,}"
      done
      return 1
    }

    # Flags that consume the next argument. Only the read verbs reach here, so
    # an unlisted flag can cause a false refusal, never a missed resource.
    takes_value() {
      case "$1" in
        -n | --namespace | -o | --output | -l | --selector | -L | --label-columns | \
          --field-selector | --request-timeout | --sort-by | --template | \
          --chunk-size | --api-version | --api-group | --categories | --verbs | \
          -c | --container | --since | --since-time | --tail | \
          --limit-bytes | --max-log-requests | --pod-running-timeout | --for | --types | \
          --profile | --profile-output | --cache-dir | --log-flush-frequency | \
          --certificate-authority | --client-certificate | --client-key | \
          --tls-server-name | --username | --password | --as-uid)
          return 0
          ;;
      esac
      return 1
    }

    # pflag bundles short flags: -Af/dev/null is -A plus -f /dev/null, and
    # -Ashttp://host is -A plus -s http://host. So a single-dash group is
    # refused when it contains "s" (server) for any verb, and "f" (filename)
    # or "k" (kustomize) for get and describe. Groups without those letters
    # (-A, -n, -o, -l, -w, -v, -h) pass through, and "logs -f" keeps working.
    # First argument is the verb, second is the whole argument.
    check_short() {
      case "$2" in
        -*s*)
          refuse_flag "$2"
          ;;
      esac
      case "$1" in
        get | describe)
          case "$2" in
            -*f* | -*k*)
              refuse_selection "$2"
              ;;
          esac
          ;;
      esac
    }

    check_args() {
      local verb="$1" arg name skip_next=0 after_separator=0
      shift
      for arg in "$@"; do
        if [ "$skip_next" -eq 1 ]; then
          skip_next=0
          continue
        fi
        if [ "$after_separator" -eq 1 ]; then
          # After the bare "--" separator every dash argument follows the
          # same short-arg letter rule.
          case "$arg" in
            -*) check_short "$verb" "$arg" ;;
          esac
        elif [ "$arg" = "--" ]; then
          after_separator=1
          continue
        elif [ "''${arg#-}" != "$arg" ]; then
          case "$arg" in
            --*)
              name="''${arg%%=*}"
              case "$name" in
                --kubeconfig | --context | --server | --cluster | --token | \
                  --user | --username | --password | --as | --as-uid | \
                  --as-group | --certificate-authority | --client-certificate | \
                  --client-key | --tls-server-name | --insecure-skip-tls-verify | \
                  --raw)
                  refuse_flag "$arg"
                  ;;
              esac
              if [ "$verb" = get ] || [ "$verb" = describe ]; then
                case "$name" in
                  --filename | --kustomize)
                    refuse_selection "$arg"
                    ;;
                esac
              fi
              if [ "$name" = "$arg" ] && takes_value "$arg"; then
                skip_next=1
              fi
              ;;
            *)
              check_short "$verb" "$arg"
              if takes_value "$arg"; then
                skip_next=1
              fi
              ;;
          esac
          continue
        fi
        if [ "$verb" = get ] || [ "$verb" = describe ]; then
          if forbidden_resource "$arg"; then
            refuse_resource "$arg"
          fi
        fi
      done
    }

    : "''${HOME:?HOME is not set}"
    export KUBECONFIG="$HOME/.kube/config"

    verb="''${1:-}"

    case "$verb" in
      -h | --help)
        usage
        exit 0
        ;;
      "")
        usage >&2
        exit 2
        ;;
      get | describe | logs | top | events | version | api-resources | explain | cluster-info)
        check_args "$verb" "''${@:2}"
        exec kubectl "$@"
        ;;
      *)
        printf 'kubectl-ro: refusing verb "%s": this wrapper is read-only\n' "$verb" >&2
        usage >&2
        exit 1
        ;;
    esac
  '';

  meta = {
    description = "Read-only kubectl wrapper that pins the kubeconfig, rejects context/credential overrides, and refuses Secret and ConfigMap reads";
    mainProgram = "kubectl-ro";
  };
}
