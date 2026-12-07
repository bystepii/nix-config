{ pkgs }:
pkgs.writeShellApplication {
  name = "pi-ro";
  runtimeInputs = [ pkgs.openssh ];

  # SC2029 warns that "$@" expands on the client side. That is intended: every
  # argument is validated against a fixed character set before it reaches ssh,
  # so nothing unquoted or unvalidated is ever re-parsed by the remote shell.
  excludeShellChecks = [ "SC2029" ];

  text = ''
    host="raspberrypi.home"
    ssh_opts=(-o BatchMode=yes -o ConnectTimeout=5)

    usage() {
      cat <<'EOF'
    pi-ro - read-only Raspberry Pi wrapper (host: raspberrypi.home)

    Allowed commands (exact arity, no extra arguments):
      uptime
      df -h
      free -h
      systemctl status <unit>
      journalctl -u <unit> -n <N> --no-pager
      pihole status       (CLI absent on this Pi; use docker ps for Pi-hole)
      wg show             (requires root on the Pi)
      vcgencmd measure_temp
      docker ps           (Pi-hole/Docker check)

    Every argument must match [A-Za-z0-9_.@:,=/+-]; shell metacharacters and
    newlines are rejected. Unit names must match [A-Za-z0-9_.@-]; the journal
    line count must be digits.

    Mutating or unlisted commands are rejected, including reboot, shutdown,
    systemctl start|stop|restart|enable|disable, apt, nixos-rebuild, rm,
    wg set, and docker restart|rm.

    Usage: pi-ro <command> [arguments...]
    EOF
    }

    die() {
      printf 'pi-ro: %s\n' "$*" >&2
      exit 1
    }

    refuse() {
      printf 'pi-ro: refusing "%s": not in the read-only allowlist\n' "$*" >&2
      printf 'pi-ro: run "pi-ro --help" for the allowlist\n' >&2
      exit 1
    }

    valid_unit() {
      [[ $1 =~ ^[A-Za-z0-9_.@-]+$ ]]
    }

    run() {
      local status=0
      ssh "''${ssh_opts[@]}" "$host" "$@" || status=$?
      if [ "$status" -eq 0 ]; then
        return 0
      fi
      if [ "$status" -eq 255 ]; then
        printf 'pi-ro: could not reach %s over ssh (exit 255); check the LAN or WireGuard and the ssh host key\n' "$host" >&2
      else
        printf 'pi-ro: %s: the remote command exited with status %d\n' "$host" "$status" >&2
      fi
      exit "$status"
    }

    if [ "$#" -eq 0 ]; then
      usage >&2
      exit 2
    fi

    case "$1" in
      -h | --help)
        usage
        exit 0
        ;;
    esac

    for arg in "$@"; do
      if ! [[ $arg =~ ^[A-Za-z0-9_.@:,=/+-]+$ ]]; then
        die "argument contains disallowed characters: $arg"
      fi
    done

    case "$1" in
      uptime)
        if [ "$#" -ne 1 ]; then
          refuse "uptime takes no arguments"
        fi
        run uptime
        ;;
      df)
        if [ "$#" -ne 2 ] || [ "$2" != "-h" ]; then
          refuse "df is limited to: df -h"
        fi
        run df -h
        ;;
      free)
        if [ "$#" -ne 2 ] || [ "$2" != "-h" ]; then
          refuse "free is limited to: free -h"
        fi
        run free -h
        ;;
      systemctl)
        if [ "$#" -ne 3 ]; then
          refuse "systemctl is limited to: systemctl status <unit>"
        fi
        if [ "$2" != "status" ]; then
          refuse "systemctl is limited to 'status', got '$2'"
        fi
        if ! valid_unit "$3"; then
          refuse "invalid unit name '$3'"
        fi
        run systemctl status "$3"
        ;;
      journalctl)
        if [ "$#" -ne 6 ]; then
          refuse "journalctl is limited to: journalctl -u <unit> -n <N> --no-pager"
        fi
        if [ "$2" != "-u" ] || [ "$4" != "-n" ] || [ "$6" != "--no-pager" ]; then
          refuse "journalctl is limited to: journalctl -u <unit> -n <N> --no-pager"
        fi
        if ! valid_unit "$3"; then
          refuse "invalid unit name '$3'"
        fi
        if ! [[ $5 =~ ^[0-9]{1,6}$ ]]; then
          refuse "journal line count must be digits, got '$5'"
        fi
        run journalctl -u "$3" -n "$5" --no-pager
        ;;
      pihole)
        if [ "$#" -ne 2 ] || [ "$2" != "status" ]; then
          refuse "pihole is limited to: pihole status"
        fi
        run pihole status
        ;;
      wg)
        if [ "$#" -ne 2 ] || [ "$2" != "show" ]; then
          refuse "wg is limited to: wg show"
        fi
        run wg show
        ;;
      vcgencmd)
        if [ "$#" -ne 2 ] || [ "$2" != "measure_temp" ]; then
          refuse "vcgencmd is limited to: vcgencmd measure_temp"
        fi
        run vcgencmd measure_temp
        ;;
      docker)
        if [ "$#" -ne 2 ] || [ "$2" != "ps" ]; then
          refuse "docker is limited to: docker ps"
        fi
        run docker ps
        ;;
      *)
        refuse "unknown command '$1'"
        ;;
    esac
  '';

  meta = {
    description = "Read-only Raspberry Pi wrapper (raspberrypi.home) with a strict command allowlist";
    mainProgram = "pi-ro";
  };
}
