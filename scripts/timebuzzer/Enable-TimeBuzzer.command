#!/bin/zsh
set -eu
cd "${0:A:h}"
app="$PWD/Cull-TimeBuzzer.app"
if [[ -d "$app" ]]; then
    /usr/bin/codesign --verify --strict "$app"
    if /usr/bin/pgrep -f '/Cull\.app/Contents/MacOS/cull($| )' >/dev/null; then
        echo 'Quit the regular Cull app first, then open this launcher again.'
        exit 1
    fi
fi
/usr/bin/python3 -B install.py
if /usr/bin/pgrep -x Hammerspoon >/dev/null; then
    /usr/bin/python3 - <<'PY'
import subprocess
try:
    subprocess.run(["/Applications/Hammerspoon.app/Contents/Frameworks/hs/hs",
                    "-c", "hs.timer.doAfter(0.2, hs.reload)"], timeout=4, check=True)
    print("Requested Hammerspoon reload.")
except (OSError, subprocess.SubprocessError):
    print("Choose Reload Config from the Hammerspoon menu.")
PY
else
    /usr/bin/open -a Hammerspoon
fi
if [[ -d "$app" ]]; then
    /usr/bin/open "$app"
fi
