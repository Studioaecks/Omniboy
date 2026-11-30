#!/bin/sh
# Removes "Omniboy" from the list of sessions on the login screen.
# Nothing else was installed, so this is the whole uninstall. Saves and
# settings stay in the omniboy-data folder beside the program.
set -eu

target=/usr/share/xsessions/omniboy.desktop

if [ ! -e "$target" ]; then
    echo "Omniboy is not installed as a session. Nothing to do."
    exit 0
fi
if [ "$(id -u)" -ne 0 ]; then
    echo "This removes $target, so it needs administrator rights:" >&2
    echo "  sudo $0" >&2
    exit 1
fi
rm -f "$target"
echo "Done. Omniboy is no longer a session on the login screen."
