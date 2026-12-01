#!/usr/bin/env bash
# Remakes the reference venvs the audit checks run in (reference/.venv-*), as they were made:
# the same Python, the exact versions of scripts/venvs/<name>.txt (pip freeze), and the local
# checkouts of reference/ at their pinned commits. Usage: scripts/venvs/make.sh <name>...|all
# .venv-octoprint-313 and inkscape-silhouette/.venv are made elsewhere (not here).
set -euo pipefail
cd "$(dirname "$0")/../../reference"
UV="$HOME/.local/share/uv/python"
python_of() {
  case $1 in
    audit|octoprint) echo /opt/homebrew/opt/python@3.14/bin/python3.14 ;;
    prusalink) echo /Library/Developer/CommandLineTools/usr/bin/python3 ;;
    spoolman) echo "$UV/cpython-3.12.13-macos-aarch64-none/bin/python3.12" ;;
    connect-sdk-313) echo "$UV/cpython-3.13.12-macos-aarch64-none/bin/python3.13" ;;
    *) echo "unknown venv $1" >&2; exit 2 ;;
  esac
}
local_of() {
  case $1 in
    audit) echo ./labelle ;;
    prusalink) echo ./gcode-metadata ./Prusa-Connect-SDK-Printer-c0d7d233 ./Prusa-Link ;;
    connect-sdk-313) echo ./gcode-metadata ./Prusa-Connect-SDK-Printer-c0d7d233 ;;
  esac
}
names=("$@"); [ "${1:-}" = all ] && names=(audit octoprint prusalink spoolman connect-sdk-313)
for n in "${names[@]}"; do
  v=".venv-$n"
  rm -rf "$v"
  "$(python_of "$n")" -m venv "$v"
  # shellcheck disable=SC2046
  "$v/bin/pip" install -q --no-deps -r "../scripts/venvs/$n.txt" $(local_of "$n")
  echo "$v: $("$v/bin/python" -V)"
done
