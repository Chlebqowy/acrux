#!/bin/sh
# Package post-install: ask every running Acrux to restart once it is idle. It runs as root, and
# the request is a file in each user's own state folder, so it is made as that user.
# Never fails: the package is installed either way.
bin=${1:-/usr/bin/acrux-ai}

if [ -d /proc/self ]; then
    for pid in $(pgrep -x acrux-ai 2>/dev/null); do
        user=$(ps -o user= -p "$pid" | tr -d ' ')
        home=$(tr '\0' '\n' <"/proc/$pid/environ" | sed -n 's/^HOME=//p')
        state=$(tr '\0' '\n' <"/proc/$pid/environ" | sed -n 's/^XDG_STATE_HOME=//p')
        [ -n "$user" ] && [ -n "$home" ] || continue
        runuser -u "$user" -- env HOME="$home" XDG_STATE_HOME="$state" "$bin" --restart || true
    done
else
    # macOS
    for user in $(ps -axo user=,comm= | awk '$0 ~ /\/acrux-ai$/ { print $1 }' | sort -u); do
        sudo -u "$user" -H "$bin" --restart || true
    done
fi
exit 0
