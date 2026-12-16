#!/bin/zsh
cd "${0:A:h}" || exit 1
py="$HOME/.cache/codex-runtimes/codex-primary-runtime/dependencies/python/bin/python3"
[[ -x "$py" ]] || py=python3
/usr/bin/osascript -l JavaScript pad.js | "$py" -u demo.py --live
