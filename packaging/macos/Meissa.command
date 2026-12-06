#!/bin/sh
cd "$HOME" || exit 1
exec "$(dirname "$0")/../MacOS/meissa-cli"
