#!/bin/bash
# Screenshot and pixel helpers for the Plymouth test. Test image only.
#   shot.sh grab NAME                    screenshot of the X root window to $OUT/NAME.png
#   shot.sh hex NAME X Y                 colour of one pixel as RRGGBB
#   shot.sh near NAME X Y W H COLOR [F]  pixels in the box within F% (default 6) of COLOR
#   shot.sh notink NAME X Y W H          pixels in the box that are not ink
set -eu
OUT=${OUT:-/out}
DISPLAY=${DISPLAY:-:9}; export DISPLAY
INK='#16141A'
cmd=${1:?}; name=${2:?}
img="$OUT/$name.png"
case "$cmd" in
  grab) import -window root "$img" ;;
  hex)  convert "$img" -format '%[hex:p{'"$3,$4"'}]' info: ; echo ;;
  near) convert "$img" -crop "${5}x${6}+$3+$4" +repage -fuzz "${8:-6}%" \
          -fill white -opaque "$7" -fill black +opaque white \
          -format '%[fx:round(mean*w*h)]' info: ; echo ;;
  notink) convert "$img" -crop "${5}x${6}+$3+$4" +repage -fuzz 3% \
          -fill black -opaque "$INK" -fill white +opaque black \
          -format '%[fx:round(mean*w*h)]' info: ; echo ;;
  *) echo "usage: shot.sh grab|hex|near|notink" >&2; exit 2 ;;
esac
