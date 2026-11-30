#!/bin/sh
# Adds "Omniboy" to the list of sessions on this computer's login screen.
#
# After this, pick a user on the login screen, choose the Omniboy session
# (usually a small gear or menu near the password box), and sign in: the
# computer opens straight into the game. Switching on the PC in the game
# shows the login screen again, where you sign in to a normal desktop.
#
# Only one small file is written, and uninstall-session.sh removes it.
# Use an account made for Omniboy, not the one you work in.
set -eu

here=$(cd "$(dirname "$0")/.." && pwd)
program="$here/omniboy"
target=/usr/share/xsessions/omniboy.desktop

if [ ! -f "$program" ]; then
    echo "Could not find the omniboy program at $program" >&2
    exit 1
fi
case "$program" in
    *[\"\\\`\$]*)
        echo "Please move Omniboy to a folder without quotes or \$ in its name." >&2
        exit 1
        ;;
esac
if [ "$(id -u)" -ne 0 ]; then
    echo "This writes $target, so it needs administrator rights:" >&2
    echo "  sudo $0" >&2
    exit 1
fi

# Unpacking a download can lose the mark that says "this is a program".
chmod +x "$program"

mkdir -p "$(dirname "$target")"
cat > "$target" <<DESKTOP
[Desktop Entry]
Name=Omniboy
Comment=Sign in to a game. The PC in your room leads to the computer.
Exec="$program" --session
Type=Application
DesktopNames=Omniboy
DESKTOP
chmod 644 "$target"

echo "Done. Omniboy is now a session on the login screen."
echo "The folder $here must stay where it is, readable by the account that uses it."
echo "To undo: sudo $here/linux/uninstall-session.sh"
