#!/bin/bash
# dvd.step installer for macOS: copies the VST3 and the CLAP into your
# plugin folders and lifts the macOS block on plugins from the internet.
# First time: right click this file > Open > Open (macOS asks once).
NAME="dvd.step"
cd "$(dirname "$0")" || exit 1
VST3="$HOME/Library/Audio/Plug-Ins/VST3"
CLAP="$HOME/Library/Audio/Plug-Ins/CLAP"
echo
echo "  Installing $NAME ..."
if [ ! -d "$NAME.vst3" ]; then
  echo "  $NAME.vst3 not found next to this file. Unzip the whole folder first."
  read -n 1 -s -r -p "  Press any key to close."
  exit 1
fi
mkdir -p "$VST3" "$CLAP"
rm -rf "$VST3/$NAME.vst3" "$CLAP/$NAME.clap"
cp -R "$NAME.vst3" "$VST3/"
[ -d "$NAME.clap" ] && cp -R "$NAME.clap" "$CLAP/"
for p in "$VST3/$NAME.vst3" "$CLAP/$NAME.clap"; do
  [ -e "$p" ] || continue
  xattr -dr com.apple.quarantine "$p" 2>/dev/null
  codesign --force --deep -s - "$p" >/dev/null 2>&1
done
echo "  VST3: $VST3/$NAME.vst3"
[ -e "$CLAP/$NAME.clap" ] && echo "  CLAP: $CLAP/$NAME.clap"
echo
echo "  Done. Restart your DAW or rescan plugins."
echo "  Fertig. DAW neu starten oder Plugins neu scannen."
echo
read -n 1 -s -r -p "  Press any key to close."
echo
