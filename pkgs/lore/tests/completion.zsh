#!/usr/bin/env zsh
# Smoke test: the `_lore` dispatcher forwards `lore backlog <TAB>` to
# Backlog's dynamic completion and leaves every other command to `_lore_clap`.
set -u

tmp=$(mktemp) || exit 1
trap 'rm -f $tmp' EXIT

fail() { print -r -- "FAIL: $*" >&2; exit 1; }

# Stubs. `backlog` records its args because `_lore` calls it in a command
# substitution; `_describe` prints the array it was handed.
backlog() {
  print -rl -- "$@" >> $tmp
  print -r -- task
  print -r -- doc
}
_describe() {
  local -a items
  items=(${(P)2})
  print -rl -- $items
}
_lore_clap() {
  print -r -- clap
}

source ${0:A:h}/../completions/_lore

# 1. `lore backlog <TAB>` delegates to Backlog for the current invocation.
words=(lore backlog '')
CURRENT=3
BUFFER='lore backlog '
CURSOR=14
: > $tmp
out=$(_lore)
[[ $(<$tmp) == $'completion\n__complete\nbacklog \n9' ]] \
  || fail "backlog args: $(<$tmp | tr '\n' ' ')"
[[ $out == $'task\ndoc' ]] || fail "describe got: $out"

# 2. `lore <TAB>` does not delegate; it defers to the clap completion.
words=(lore '')
CURRENT=2
BUFFER='lore '
CURSOR=6
: > $tmp
out=$(_lore)
[[ -s $tmp ]] && fail "lore <TAB> delegated: $(<$tmp)"
[[ $out == clap ]] || fail "expected _lore_clap, got: $out"

print -r -- ok
