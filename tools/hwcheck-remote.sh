#!/bin/sh
# Run the hardware recognition check on the duck from your computer.
#   tools/hwcheck-remote.sh [user@host] [hwcheck args...]
#   tools/hwcheck-remote.sh radxa@duck-c4ef.local --json
# Copies tools/hwcheck.py to /tmp on the duck and runs it against the Studio installed there.
# Read-only: no torque, motion or register writes. Needs SSH key login (ssh-copy-id) first.
set -eu
HOST=${1:-radxa@duck-c4ef.local}
[ $# -gt 0 ] && shift
HERE=$(cd "$(dirname "$0")" && pwd)
scp -q "$HERE/hwcheck.py" "$HOST:/tmp/armature-hwcheck.py"
ssh "$HOST" "python3 /tmp/armature-hwcheck.py $*; rc=\$?; rm -f /tmp/armature-hwcheck.py; exit \$rc"
