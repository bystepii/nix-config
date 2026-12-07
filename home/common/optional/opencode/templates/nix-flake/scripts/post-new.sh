#!/usr/bin/env bash
set -eu
if [ -f board.base ]; then
    if [ -d lore/backlog/tasks ] && [ ! -e lore/board.base ]; then
        mv board.base lore/board.base
    else
        rm -f board.base
    fi
fi
if [ -d obsidian-defaults ]; then
    mkdir -p .obsidian
    cp -r obsidian-defaults/. .obsidian/
    rm -rf obsidian-defaults
fi
src="$HOME/.local/share/obsidian/plugins"
dest=".obsidian/plugins"
mkdir -p "$dest"
enabled=""
if [ -d "$src" ]; then
    for dir in "$src"/*/; do
        [ -d "$dir" ] || continue
        id=$(basename "$dir")
        rm -rf -- "${dest:?}/${id:?}"
        cp -rL "$dir" "$dest/$id"
        chmod -R u+rwX "$dest/$id"
        enabled="${enabled:+$enabled,}\"$id\""
    done
else
    echo "post-new: plugin store missing; run home-manager switch" >&2
fi
if [ -n "$enabled" ]; then
    printf '[%s]\n' "$enabled" >.obsidian/community-plugins.json
fi
