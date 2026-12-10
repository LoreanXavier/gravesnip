#!/bin/sh
# Serialises tests that send input or read the screen, across agents and
# shells. Usage: screen-lock.sh lock <owner> | unlock | who
# The lock is a directory (mkdir is atomic). A lock older than 5 minutes is
# treated as stale and taken over.
L="${GRAVESNIP_SCREEN_LOCK:-${TEMP:-/tmp}/gravesnip-screen.lock}"
case "$1" in
  lock)
    i=0
    while ! mkdir "$L" 2>/dev/null; do
      age=$(( $(date +%s) - $(stat -c %Y "$L" 2>/dev/null || date +%s) ))
      if [ "$age" -gt 300 ]; then rm -rf "$L"; continue; fi
      i=$((i+1)); [ $i -gt 600 ] && { echo "screen lock timeout (held by $(cat "$L/owner" 2>/dev/null))"; exit 1; }
      sleep 1
    done
    echo "${2:-unknown}" > "$L/owner"; echo locked ;;
  unlock) rm -rf "$L"; echo unlocked ;;
  who) cat "$L/owner" 2>/dev/null || echo free ;;
esac
