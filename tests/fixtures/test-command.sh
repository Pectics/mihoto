#!/bin/sh
# Run beside the symlink so each test has its own commands, logs and state.
cd "${0%/*}" || exit 1
. "./${0##*/}.sh"
